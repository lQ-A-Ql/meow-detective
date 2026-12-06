use super::{manifest, projection, LineagePublicationResult, RunLineageRecoveryReport};
use domain::structure::{RunOwner, StructureResourcePolicy};
use persistence_sqlite::repositories::evidence_lineage_repo::{
    EvidenceLineageRepo, LineagePageRequest, ProjectionIntent, ProjectionState,
};
use std::{path::Path, sync::atomic::AtomicBool};

pub fn recover(
    connection: &rusqlite::Connection,
    root: &Path,
    owner: &RunOwner,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
) -> LineagePublicationResult<RunLineageRecoveryReport> {
    let repo = EvidenceLineageRepo::new(connection);
    let now = projection::now_ms()?;
    let snapshot = repo.snapshot(&owner.key.case_id)?;
    let mut cursor = None;
    let mut result = RunLineageRecoveryReport::default();
    loop {
        evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
        let page = repo.recoverable_projections_for_run(
            &owner.key,
            manifest::INVESTIGATION,
            now,
            &snapshot,
            LineagePageRequest {
                limit: policy.page_rows.min(256) as u16,
                max_bytes: policy.page_bytes.min(4 * 1024 * 1024) as u32,
                cursor,
            },
        )?;
        for intent in page.items {
            if project(connection, root, owner, policy, cancel, &intent)? {
                result.completed_intents += 1;
            } else {
                result.failed_investigation_intents += 1;
            }
        }
        cursor = page.next;
        if cursor.is_none() {
            return Ok(result);
        }
    }
}

fn project(
    connection: &rusqlite::Connection,
    root: &Path,
    owner: &RunOwner,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    intent: &ProjectionIntent,
) -> LineagePublicationResult<bool> {
    if intent.state == ProjectionState::Running {
        let tx = connection
            .unchecked_transaction()
            .map_err(persistence_sqlite::DbError::from)?;
        if !EvidenceLineageRepo::new(&tx).recover_expired_projection_for_run_in_transaction(
            &tx,
            &owner.key,
            &intent.intent_id,
            manifest::INVESTIGATION,
            projection::now_ms()?,
        )? {
            return Err(super::LineagePublicationError::Binding);
        }
        tx.commit().map_err(persistence_sqlite::DbError::from)?;
    }
    let checkpoint = super::checkpoint_for_intent(connection, &intent.case_id, &intent.intent_id)?;
    let (_, manifest, _) =
        super::recovery_manifest::load(connection, &intent.case_id, &intent.intent_id)?;
    let native = manifest::checkpoint(&manifest)?;
    if EvidenceLineageRepo::new(connection)
        .projection_intent(&intent.case_id, &native.intent_id)?
        .is_none_or(|intent| intent.state != ProjectionState::Completed)
    {
        return Err(super::LineagePublicationError::Binding);
    }
    let mut recovered = super::recover(connection, root, &checkpoint, policy, cancel)?;
    match super::drain(
        connection,
        &mut recovered,
        &owner.owner_id,
        policy,
        cancel,
        None,
    ) {
        Ok(report) => Ok(report.complete),
        Err(super::LineagePublicationError::Database(error)) => {
            let tx = connection
                .unchecked_transaction()
                .map_err(persistence_sqlite::DbError::from)?;
            let repo = EvidenceLineageRepo::new(&tx);
            let saved = repo
                .projection_intent(&intent.case_id, &intent.intent_id)?
                .ok_or(super::LineagePublicationError::Binding)?;
            repo.finish_projection_in_transaction(
                &tx,
                saved
                    .claim
                    .as_ref()
                    .ok_or(super::LineagePublicationError::Binding)?,
                &saved.progress,
                projection::now_ms()?,
                Some("investigation_write_failed"),
            )?;
            tx.commit().map_err(persistence_sqlite::DbError::from)?;
            tracing::warn!(intent_id=%intent.intent_id, %error, "Investigation projection remains pending recovery");
            Ok(false)
        }
        Err(error) => Err(error),
    }
}
