use persistence_sqlite::{
    repositories::structure_lifecycle_repo::{FollowupProjection, StructureLifecycleRepo},
    DbResult,
};
use rusqlite::Connection;

pub(super) fn complete(
    connection: &Connection,
    case_id: &str,
    pending: &[FollowupProjection],
) -> DbResult<()> {
    let transaction = connection.unchecked_transaction()?;
    let repository = StructureLifecycleRepo::new(&transaction);
    for request in pending {
        repository.mark_followup_completed(
            case_id,
            &request.run_id,
            &request.attempt_id,
            &request.projection_kind,
            request.requested_version,
        )?;
    }
    transaction.commit()?;
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/case_projection_followups.rs"]
mod tests;
