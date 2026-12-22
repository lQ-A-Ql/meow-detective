use std::{path::Path, sync::atomic::AtomicBool};

use domain::{
    evidence_lineage::LineageSnapshot,
    structure::{RunOwner, RunState, StructureResourcePolicy, StructureSubmission},
};
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::LineagePageRequest;
use persistence_sqlite::repositories::ProjectionIntent;
use persistence_sqlite::repositories::ProjectionSession;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::repositories::MAX_LINEAGE_PAGE_BYTES;
use persistence_sqlite::repositories::MAX_LINEAGE_PAGE_ROWS;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};
use source_kernel::resources::current_pool;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;

use super::{manifest, LineagePublicationError, LineagePublicationResult, RecoveredLineage};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunLineageRecoveryReport {
    pub completed_intents: u64,
    pub failed_investigation_intents: u64,
    pub unavailable_intents: u64,
}

pub(crate) struct RecoveryCursor {
    snapshot: LineageSnapshot,
    now: u64,
    projection: &'static str,
    request: Option<LineagePageRequest>,
    pending: std::vec::IntoIter<ProjectionIntent>,
    memory: Option<ResourcePermit>,
}

impl RecoveryCursor {
    pub(crate) fn for_run(
        connection: &(impl CaseReadAccess + ?Sized),
        owner: &RunOwner,
        policy: &StructureResourcePolicy,
    ) -> LineagePublicationResult<Self> {
        if connection.in_transaction() {
            return Err(LineagePublicationError::Binding);
        }
        policy
            .validate()
            .map_err(|_| LineagePublicationError::Binding)?;
        let saved = StructureRunRepo::new(connection)
            .get(&owner.key)?
            .ok_or(LineagePublicationError::Binding)?;
        let submission: StructureSubmission =
            serde_json::from_value(saved.registration.request.payload)?;
        if saved.registration.owner != *owner
            || saved.state != RunState::Running
            || submission.resource_policy != *policy
        {
            return Err(LineagePublicationError::Binding);
        }
        Ok(Self {
            snapshot: EvidenceLineageRepo::new(connection).snapshot(&owner.key.case_id)?,
            now: super::projection::now_ms()?,
            projection: manifest::PROJECTION,
            request: Some(Self::request(policy)),
            pending: Vec::new().into_iter(),
            memory: None,
        })
    }

    fn request(policy: &StructureResourcePolicy) -> LineagePageRequest {
        LineagePageRequest {
            limit: policy
                .page_rows
                .min(policy.active_work_items)
                .min(u32::from(MAX_LINEAGE_PAGE_ROWS)) as u16,
            max_bytes: policy.page_bytes.min(u64::from(MAX_LINEAGE_PAGE_BYTES)) as u32,
            cursor: None,
        }
    }

    pub(crate) fn is_canonical(&self) -> bool {
        self.projection == manifest::PROJECTION
    }

    pub(crate) fn investigations(&mut self, policy: &StructureResourcePolicy) {
        self.projection = manifest::INVESTIGATION;
        self.request = Some(Self::request(policy));
    }

    pub(crate) fn has_next(
        &mut self,
        connection: &(impl CaseReadAccess + ?Sized),
        owner: &RunOwner,
        cancel: &AtomicBool,
    ) -> LineagePublicationResult<bool> {
        if self.pending.len() != 0 {
            return Ok(true);
        }
        self.memory = None;
        let Some(request) = self.request.as_mut() else {
            return Ok(false);
        };
        let permit = current_pool().try_acquire(
            Resources {
                bytes: u64::from(request.max_bytes),
                ..Default::default()
            },
            Some(cancel),
        )?;
        let page = EvidenceLineageRepo::new(connection).recoverable_projections_for_run(
            &owner.key,
            self.projection,
            self.now,
            &self.snapshot,
            request.clone(),
        )?;
        if let Some(next) = page.next {
            request.cursor = Some(next);
        } else {
            self.request = None;
        }
        if page.items.is_empty() {
            return Ok(false);
        }
        self.memory = Some(permit);
        self.pending = page.items.into_iter();
        Ok(true)
    }

    pub(crate) fn restore_next(
        &mut self,
        connection: &mut CaseWriteSession,
        root: &Path,
        owner: &RunOwner,
        policy: &StructureResourcePolicy,
        cancel: &AtomicBool,
    ) -> LineagePublicationResult<Result<RecoveredLineage, super::LineageBinding>> {
        let intent = self
            .pending
            .as_slice()
            .first()
            .ok_or(LineagePublicationError::Binding)?;
        let restored =
            super::restore::restore_intent(connection, root, owner, intent, policy, cancel)?;
        self.pending.next();
        if self.pending.len() == 0 {
            self.memory = None;
        }
        Ok(restored)
    }
}

pub fn recover_pending_for_run(
    connection: &mut CaseWriteSession,
    root: &Path,
    owner: &RunOwner,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
) -> LineagePublicationResult<RunLineageRecoveryReport> {
    let mut cursor = RecoveryCursor::for_run(connection, owner, policy)?;
    let mut report = RunLineageRecoveryReport::default();
    let mut session = ProjectionSession::new(
        connection,
        &owner.key.case_id,
        policy.active_work_items as usize,
        policy.page_bytes as usize,
    )?;
    loop {
        while cursor.has_next(connection, owner, cancel)? {
            evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
            let Ok(mut restored) = cursor.restore_next(connection, root, owner, policy, cancel)?
            else {
                report.unavailable_intents += 1;
                continue;
            };
            match super::drain_in_session(
                connection,
                &mut restored,
                &owner.owner_id,
                policy,
                cancel,
                None,
                &mut session,
            ) {
                Ok(result) if result.complete => report.completed_intents += 1,
                Ok(_) => return Err(LineagePublicationError::Binding),
                Err(LineagePublicationError::Database(error)) if restored.is_investigation() => {
                    restored.record_investigation_failure(connection)?;
                    tracing::warn!(%error, "Investigation projection remains pending recovery");
                    report.failed_investigation_intents += 1;
                }
                Err(error) => return Err(error),
            }
        }
        if !cursor.is_canonical() {
            return Ok(report);
        }
        cursor.investigations(policy);
    }
}
