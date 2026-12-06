use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::{RunOwner, RunState, StructureResourcePolicy, StructureSubmission};
use persistence_sqlite::repositories::{
    evidence_lineage_repo::{
        EvidenceLineageRepo, LineagePageRequest, ProjectionIntent, ProjectionState,
        MAX_LINEAGE_PAGE_BYTES, MAX_LINEAGE_PAGE_ROWS,
    },
    structure_run_repo::StructureRunRepo,
};
use rusqlite::{Transaction, TransactionBehavior};

use super::{LineagePublicationError, LineagePublicationResult};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunLineageRecoveryReport {
    pub completed_intents: u64,
    pub failed_investigation_intents: u64,
    pub unavailable_intents: u64,
}

pub fn recover_pending_for_run(
    connection: &rusqlite::Connection,
    root: &Path,
    owner: &RunOwner,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
) -> LineagePublicationResult<RunLineageRecoveryReport> {
    if !connection.is_autocommit() {
        return Err(LineagePublicationError::Binding);
    }
    policy
        .validate()
        .map_err(|_| LineagePublicationError::Binding)?;
    let saved = StructureRunRepo::new(connection)
        .get(&owner.key)?
        .ok_or(LineagePublicationError::Binding)?;
    if saved.registration.owner != *owner || saved.state != RunState::Running {
        return Err(LineagePublicationError::Binding);
    }
    let submitted: StructureSubmission =
        serde_json::from_value(saved.registration.request.payload)?;
    if submitted.resource_policy != *policy {
        return Err(LineagePublicationError::Binding);
    }
    let now = super::projection::now_ms()?;
    let repository = EvidenceLineageRepo::new(connection);
    let snapshot = repository.snapshot(&owner.key.case_id)?;
    let limit = policy.page_rows.min(u32::from(MAX_LINEAGE_PAGE_ROWS)) as u16;
    let bytes = policy.page_bytes.min(u64::from(MAX_LINEAGE_PAGE_BYTES)) as u32;
    let mut cursor = None;
    let mut report = RunLineageRecoveryReport::default();
    loop {
        evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
        let _page_memory = source_kernel::resource_budget::current_pool().acquire(
            source_kernel::resource_budget::Resources {
                bytes: u64::from(bytes)
                    .checked_mul(2)
                    .ok_or(LineagePublicationError::Binding)?,
                ..Default::default()
            },
            Some(cancel),
        )?;
        let page = repository.recoverable_projections_for_run(
            &owner.key,
            super::manifest::PROJECTION,
            now,
            &snapshot,
            LineagePageRequest {
                limit,
                max_bytes: bytes,
                cursor,
            },
        )?;
        for intent in page.items {
            if recover_intent(connection, root, owner, &intent, policy, (now, cancel))? {
                report.completed_intents += 1;
            } else {
                report.unavailable_intents += 1;
            }
        }
        cursor = page.next;
        if cursor.is_none() {
            let investigation =
                super::investigation::recover(connection, root, owner, policy, cancel)?;
            report.completed_intents += investigation.completed_intents;
            report.failed_investigation_intents = investigation.failed_investigation_intents;
            return Ok(report);
        }
    }
}

fn recover_intent(
    connection: &rusqlite::Connection,
    root: &Path,
    owner: &RunOwner,
    intent: &ProjectionIntent,
    policy: &StructureResourcePolicy,
    control: (u64, &AtomicBool),
) -> LineagePublicationResult<bool> {
    let (checkpoint, manifest, _) =
        super::recovery_manifest::load(connection, &owner.key.case_id, &intent.intent_id)?;
    if manifest.binding.owner.key != owner.key {
        return Err(LineagePublicationError::Binding);
    }
    let (now, cancel) = control;
    if intent.state == ProjectionState::Running {
        let tx = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
        if !EvidenceLineageRepo::new(&tx).recover_expired_projection_for_run_in_transaction(
            &tx,
            &owner.key,
            &intent.intent_id,
            super::manifest::PROJECTION,
            now,
        )? {
            return Err(persistence_sqlite::repositories::evidence_lineage_repo::LineageRepoError::LostProjectionOwner.into());
        }
        tx.commit().map_err(persistence_sqlite::DbError::from)?;
    }
    let available = EvidenceLineageRepo::new(connection).availability(
        &domain::evidence_lineage::EvidenceRef::receipt(manifest.binding.receipt.clone())?,
    )?;
    if !available.is_available() {
        let tx = connection
            .unchecked_transaction()
            .map_err(persistence_sqlite::DbError::from)?;
        let repo = EvidenceLineageRepo::new(&tx);
        let claim = repo.claim_projection_in_transaction(
            &tx,
            &intent.case_id,
            &intent.intent_id,
            &owner.owner_id,
            now,
            300_000,
        )?;
        repo.finish_projection_in_transaction(
            &tx,
            &claim,
            &intent.progress,
            now,
            Some("source_unavailable"),
        )?;
        tx.commit().map_err(persistence_sqlite::DbError::from)?;
        return Ok(false);
    }
    let mut restored = super::recover(connection, root, &checkpoint, policy, cancel)?;
    let drained = super::drain(
        connection,
        &mut restored,
        &owner.owner_id,
        policy,
        cancel,
        None,
    )?;
    if !drained.complete {
        return Err(LineagePublicationError::Binding);
    }
    Ok(true)
}
