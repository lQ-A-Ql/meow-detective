use persistence_sqlite::repositories::FollowupProjection;
use persistence_sqlite::repositories::StructureLifecycleRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseWriteAccess;
use persistence_sqlite::CaseWriteSession;
use persistence_sqlite::DbResult;

pub(super) fn complete(
    connection: &mut CaseWriteSession,
    case_id: &str,
    pending: &[FollowupProjection],
) -> DbResult<()> {
    connection.with_immediate_tx(|transaction| {
        let repository = StructureLifecycleRepo::new(transaction);
        for request in pending {
            repository.mark_followup_completed(
                case_id,
                &request.run_id,
                &request.attempt_id,
                &request.projection_kind,
                request.requested_version,
            )?;
        }
        Ok(())
    })
}

pub(super) fn source_requests(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case_id: &str,
) -> DbResult<Vec<(domain::DataSourceId, String)>> {
    let mut pending = Vec::new();
    let sources = persistence_sqlite::repositories::DataSourceRepo::new(connection);
    for source in sources.find_by_case(&domain::CaseId(case_id.into()))? {
        if !sources.find_storage(&source.id)?.is_some_and(|storage| {
            matches!(storage.import_state.as_str(), "ready" | "ready_metadata")
        }) {
            continue;
        }
        let source_connection = persistence_source::control::open_registered_source_db_read_only(
            connection, root, &source.id,
        )?;
        if let Some(generation) =
            persistence_source::publication::case_projection_requested(&source_connection)?
        {
            if StructureLifecycleRepo::new(connection)
                .completed_source_projection(case_id, &source.id.0)?
                .as_deref()
                != Some(&generation)
            {
                pending.push((source.id, generation));
            }
        }
    }
    Ok(pending)
}

pub(super) fn complete_sources(
    connection: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    pending: &[(domain::DataSourceId, String)],
) -> DbResult<()> {
    for (source, generation) in pending {
        StructureLifecycleRepo::new(connection)
            .complete_source_projection(case_id, &source.0, generation)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/case_projection_followups.rs"]
mod tests;
