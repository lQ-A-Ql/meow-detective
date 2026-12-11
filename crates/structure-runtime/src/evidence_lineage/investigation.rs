use super::{manifest, projection, LineagePublicationResult, RunLineageRecoveryReport};
use domain::structure::{RunOwner, StructureResourcePolicy};
use persistence_sqlite::repositories::evidence_lineage_repo::{
    EvidenceLineageRepo, LineagePageRequest, ProjectionIntent, ProjectionState,
    MAX_LINEAGE_PAGE_BYTES, MAX_LINEAGE_PAGE_ROWS,
};
use std::{path::Path, sync::atomic::AtomicBool};

enum ProjectionOutcome {
    Completed,
    Failed,
    Unavailable,
}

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
                limit: policy.page_rows.min(u32::from(MAX_LINEAGE_PAGE_ROWS)) as u16,
                max_bytes: policy.page_bytes.min(u64::from(MAX_LINEAGE_PAGE_BYTES)) as u32,
                cursor,
            },
        )?;
        for intent in page.items {
            match project(connection, root, owner, policy, cancel, &intent)? {
                ProjectionOutcome::Completed => result.completed_intents += 1,
                ProjectionOutcome::Failed => result.failed_investigation_intents += 1,
                ProjectionOutcome::Unavailable => result.unavailable_intents += 1,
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
) -> LineagePublicationResult<ProjectionOutcome> {
    let resolved = super::recovery_manifest::load(connection, &intent.case_id, &intent.intent_id)?;
    let native = resolved.identity.checkpoint(manifest::PROJECTION)?;
    if EvidenceLineageRepo::new(connection)
        .projection_intent(&intent.case_id, &native.intent_id)?
        .is_none_or(|intent| intent.state != ProjectionState::Completed)
    {
        return Err(super::LineagePublicationError::Binding);
    }
    if !super::recovery_state::prepare(
        connection,
        owner,
        intent,
        &resolved.manifest,
        projection::now_ms()?,
    )? {
        return Ok(ProjectionOutcome::Unavailable);
    }
    let mut recovered =
        super::recovery::recover_resolved(connection, root, resolved, policy, cancel)?;
    match super::drain(
        connection,
        &mut recovered,
        &owner.owner_id,
        policy,
        cancel,
        None,
    ) {
        Ok(report) if report.complete => Ok(ProjectionOutcome::Completed),
        Ok(_) => Err(super::LineagePublicationError::Binding),
        Err(super::LineagePublicationError::Database(error)) => {
            record_failure(connection, &intent.case_id, &intent.intent_id)?;
            tracing::warn!(intent_id=%intent.intent_id, %error, "Investigation projection remains pending recovery");
            Ok(ProjectionOutcome::Failed)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn record_failure(
    connection: &rusqlite::Connection,
    case: &str,
    intent: &str,
) -> LineagePublicationResult<()> {
    let tx = connection
        .unchecked_transaction()
        .map_err(persistence_sqlite::DbError::from)?;
    let repo = EvidenceLineageRepo::new(&tx);
    let saved = repo
        .projection_intent(case, intent)?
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
    Ok(())
}
