use std::{
    collections::{BTreeSet, VecDeque},
    sync::atomic::Ordering,
    time::Duration,
};

use domain::structure::{ConflictReason, TargetFailure};
use evidence_lineage::{LineagePublicationError, RecoveredLineage, RecoveryCursor};
use persistence_sqlite::repositories::{ActivityLineageState, StructureRunRepo};
use source_kernel::resources::ResourceError;
use source_kernel::resources::Resources;
use source_kernel::resources::Workspace;

use super::{
    coordinator::Coordinator, investigation_task::PendingInvestigation, lineage_completion,
    RuntimeError, RuntimeStart,
};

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

    /// An extant projection lease is not loss of the Run owner. Wait only
    /// at the idle boundary; unrelated work can proceed before we get here.
    pub(super) fn complete_idle_cycle(
        &mut self,
        rescanned: &mut BTreeSet<String>,
    ) -> Result<bool, RuntimeError> {
        if self.publishing.is_empty() {
            return Ok(true);
        }
        super::persistence::require_running_owner(&self.start)?;
        evidence_core::reader::check_read_control(
            self.start.cancel,
            self.start.request.resource_policy.deadline_unix_ms,
        )
        .map_err(super::proof_state::classify)?;
        let now = evidence_lineage::projection_now_ms()?;
        let (completed, refresh, wait) = self.idle_publications(rescanned, now)?;
        let restored = !completed.is_empty();
        for key in completed {
            self.restore_output(&key)?;
        }
        if refresh {
            self.recovery = LineageRecovery::new(&self.start)?;
        } else if !restored {
            let wait = wait.ok_or(RuntimeError::LostOwner)?;
            std::thread::park_timeout(wait.min(Duration::from_millis(250)));
        }
        Ok(false)
    }

    fn idle_publications(
        &self,
        rescanned: &mut BTreeSet<String>,
        now: u64,
    ) -> Result<(Vec<String>, bool, Option<Duration>), RuntimeError> {
        rescanned.retain(|key| self.publishing.contains(key));
        let repo = StructureRunRepo::new(&*self.start.connection);
        let mut completed = Vec::new();
        let mut refresh = false;
        let mut wait: Option<Duration> = None;
        for key in &self.publishing {
            match repo.activity_lineage_state(self.start.owner, key)? {
                Some(ActivityLineageState::Complete) => completed.push(key.clone()),
                Some(ActivityLineageState::Leased { until_ms }) if until_ms > now => {
                    rescanned.remove(key);
                    let remaining = Duration::from_millis(until_ms - now);
                    wait = Some(wait.map_or(remaining, |prior| prior.min(remaining)));
                }
                Some(ActivityLineageState::Recoverable | ActivityLineageState::Leased { .. }) => {
                    refresh |= rescanned.insert(key.clone());
                }
                None => return Err(RuntimeError::LostOwner),
            }
        }
        Ok((completed, refresh, wait))
    }

    pub(super) fn advance_recovery(
        &mut self,
        namespace_writer_outstanding: bool,
        allow_resident_target_bypass: bool,
    ) -> Result<bool, RuntimeError> {
        let expired = {
            let (lineage, permit) = self
                .recovery
                .current
                .as_mut()
                .ok_or(RuntimeError::InvalidOutput)?;
            let _scope = permit.pool().enter();
            let key = lineage.binding().work_key.clone();
            use lineage_completion::{drain_for_coordinator, AdmittedAdvance};
            match drain_for_coordinator(
                &mut self.start,
                &mut self.readiness,
                &self.resources,
                &key,
                "publication_recovery",
                lineage,
                &mut self.projection,
                namespace_writer_outstanding,
                allow_resident_target_bypass,
            )? {
                AdmittedAdvance::Deferred => return Ok(false),
                AdmittedAdvance::Advanced => return Ok(true),
                AdmittedAdvance::Expired => true,
                AdmittedAdvance::Complete => false,
            }
        };
        let (lineage, _permit) = self.recovery.current.take().expect("active recovery");
        let binding = lineage.binding();
        if expired {
            if binding.owner == *self.start.owner && self.publishing.contains(&binding.work_key) {
                self.withhold_output(&binding.work_key, TargetFailure::DeadlineExceeded);
                return Ok(true);
            }
            return Err(RuntimeError::Target(TargetFailure::DeadlineExceeded));
        }
        if binding.owner == *self.start.owner && self.publishing.contains(&binding.work_key) {
            self.restore_output(&binding.work_key)?;
        }
        Ok(true)
    }
}
