use persistence_sqlite::repositories::FollowupProjection;
use persistence_sqlite::repositories::StructureLifecycleRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseWriteTx;
use persistence_sqlite::DbResult;

#[derive(PartialEq, Eq)]
pub(super) struct SourceProjectionInput {
    pub(super) source: domain::DataSourceId,
    revision: domain::structure::SourceRevisionRef,
    pub(super) generation: Option<String>,
}

pub(super) fn complete(
    transaction: &CaseWriteTx<'_>,
    case_id: &str,
    pending: &[FollowupProjection],
    sources: &[(domain::DataSourceId, String)],
) -> DbResult<()> {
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
    for (source, generation) in sources {
        repository.complete_source_projection(case_id, &source.0, generation)?;
    }
    Ok(())
}

pub(super) fn source_requests(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case_id: &str,
) -> DbResult<Vec<(domain::DataSourceId, String)>> {
    pending_sources(
        connection,
        case_id,
        &source_inputs(connection, root, case_id)?,
    )
}

pub(super) fn source_inputs(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case_id: &str,
) -> DbResult<Vec<SourceProjectionInput>> {
    let mut inputs = Vec::new();
    let sources = persistence_sqlite::repositories::DataSourceRepo::new(connection);
    let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(connection);
    for source in sources.find_by_case(&domain::CaseId(case_id.into()))? {
        if !sources.find_storage(&source.id)?.is_some_and(|storage| {
            matches!(storage.import_state.as_str(), "ready" | "ready_metadata")
        }) {
            continue;
        }
        let source_connection = persistence_source::control::open_registered_source_db_read_only(
            connection, root, &source.id,
        )?;
        inputs.push(SourceProjectionInput {
            revision: revisions.current(case_id, &source.id.0)?.0,
            source: source.id,
            generation: persistence_source::publication::case_projection_requested(
                &source_connection,
            )?,
        });
    }
    inputs.sort_unstable_by(|a, b| a.source.0.cmp(&b.source.0));
    Ok(inputs)
}

pub(super) fn pending_sources(
    connection: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    inputs: &[SourceProjectionInput],
) -> DbResult<Vec<(domain::DataSourceId, String)>> {
    let mut pending = Vec::new();
    let repository = StructureLifecycleRepo::new(connection);
    for input in inputs {
        if let Some(generation) = &input.generation {
            if repository
                .completed_source_projection(case_id, &input.source.0)?
                .as_ref()
                != Some(generation)
            {
                pending.push((input.source.clone(), generation.clone()));
            }
        }
    }
    Ok(pending)
}

#[cfg(test)]
#[path = "../../tests/unit/case_projection_followups.rs"]
mod tests;
