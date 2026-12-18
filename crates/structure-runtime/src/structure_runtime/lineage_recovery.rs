use std::{collections::VecDeque, sync::atomic::Ordering};

use domain::structure::{ConflictReason, TargetFailure};
use source_kernel::resources::ResourceError;
use source_kernel::resources::Resources;
use source_kernel::resources::Workspace;

use super::{
    coordinator::Coordinator, investigation_task::PendingInvestigation, lineage_completion,
    RuntimeError, RuntimeStart,
};
use crate::evidence_lineage::{LineagePublicationError, RecoveredLineage, RecoveryCursor};

#[derive(Default)]
pub(super) struct LineageRecovery {
    cursor: Option<RecoveryCursor>,
    current: Option<(RecoveredLineage, Workspace)>,
}

impl LineageRecovery {
    pub(super) fn new(start: &RuntimeStart<'_>) -> Result<Self, RuntimeError> {
        if start.cancel.load(Ordering::Acquire) {
            return Ok(Self::default());
        }
        Ok(Self {
            cursor: Some(RecoveryCursor::for_run(
                &*start.connection,
                start.owner,
                &start.request.resource_policy,
            )?),
            current: None,
        })
    }

    pub(super) fn is_pending(&self) -> bool {
        self.cursor.is_some()
    }

    pub(super) fn canonical_pending(&self) -> bool {
        self.cursor
            .as_ref()
            .is_some_and(RecoveryCursor::is_canonical)
    }

    pub(super) fn resident(&self) -> usize {
        usize::from(self.current.is_some())
    }
}

impl Coordinator<'_> {
    pub(super) fn admit_recovery(
        &mut self,
        investigations: &mut VecDeque<Box<PendingInvestigation>>,
        other_work: usize,
    ) -> Result<(), RuntimeError> {
        let resident = other_work + investigations.len();
        if self.recovery.current.is_some() || resident >= self.window_limit() {
            return Ok(());
        }
        let Some(cursor) = self.recovery.cursor.as_mut() else {
            return Ok(());
        };
        let start = &mut self.start;
        let policy = &start.request.resource_policy;
        loop {
            match cursor.has_next(&*start.connection, start.owner, start.cancel) {
                Ok(true) => break,
                Ok(false) if cursor.is_canonical() => cursor.investigations(policy),
                Ok(false) => {
                    self.recovery.cursor = None;
                    return Ok(());
                }
                Err(LineagePublicationError::Resource(ResourceError::Busy)) if resident > 0 => {
                    return Ok(());
                }
                Err(error) => return Err(lineage_completion::classify(error)),
            }
        }
        let permit = match self.resources.pool().try_workspace(
            Resources {
                bytes: policy
                    .page_bytes
                    .checked_mul(2)
                    .ok_or(RuntimeError::Capacity)?,
                ..Default::default()
            },
            start.cancel,
        ) {
            Ok(permit) => permit,
            Err(ResourceError::Busy) if resident > 0 => return Ok(()),
            Err(error) => return Err(super::proof_state::classify(error.into_io())),
        };
        let restored = {
            let _scope = permit.pool().enter();
            cursor.restore_next(
                &mut *start.connection,
                start.case_root,
                start.owner,
                policy,
                start.cancel,
            )?
        };
        match restored {
            Ok(lineage) if lineage.is_investigation() => {
                investigations.push_back(Box::new(PendingInvestigation::new(lineage, permit)));
            }
            Ok(lineage) => self.recovery.current = Some((lineage, permit)),
            Err(binding) => {
                if cursor.is_canonical()
                    && binding.owner == *start.owner
                    && self.publishing.contains(&binding.work_key)
                {
                    self.withhold_output(
                        &binding.work_key,
                        TargetFailure::Conflicted {
                            reason: ConflictReason::InputChanged,
                        },
                    );
                }
                tracing::warn!(work_key=%binding.work_key, "Historical lineage inputs are unavailable");
            }
        }
        Ok(())
    }

    pub(super) fn advance_recovery(&mut self) -> Result<bool, RuntimeError> {
        {
            let (lineage, permit) = self
                .recovery
                .current
                .as_mut()
                .ok_or(RuntimeError::InvalidOutput)?;
            let _scope = permit.pool().enter();
            match lineage_completion::drain_page(&mut self.start, lineage, &mut self.projection) {
                Ok(true) => {}
                Ok(false) => return Ok(true),
                // Keep the recovered intent and its cursor while another task holds the budget.
                Err(error) if super::proof_state::is_admission_busy(&error) => return Ok(false),
                Err(error) => return Err(error),
            }
        }
        let (lineage, _permit) = self.recovery.current.take().expect("active recovery");
        let binding = lineage.binding();
        if binding.owner == *self.start.owner && self.publishing.contains(&binding.work_key) {
            self.restore_output(&binding.work_key)?;
        }
        Ok(true)
    }
}
