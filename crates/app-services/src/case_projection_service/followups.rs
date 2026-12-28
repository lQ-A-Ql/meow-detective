use persistence_sqlite::repositories::FollowupProjection;
use persistence_sqlite::repositories::StructureLifecycleRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseWriteTx;
use persistence_sqlite::DbResult;

#[derive(serde::Serialize, PartialEq, Eq)]
pub(super) struct SourceProjectionInput {
    pub(super) source: domain::DataSourceId,
    revision: domain::structure::SourceRevisionRef,
    pub(super) generation: Option<String>,
    storage_generation: String,
    catalog_revision: u64,
    artifact_revision: u64,
    timeline_revision: u64,
}

#[derive(serde::Serialize, PartialEq, Eq)]
pub(super) struct ProjectionInputs {
    pub(super) sources: Vec<SourceProjectionInput>,
    hosts: Vec<(String, String)>,
}

pub(super) fn identity(inputs: &ProjectionInputs) -> DbResult<String> {
    domain::structure::canonical_blake3("case-projection-inputs-blake3-v1", inputs)
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
}

pub(super) fn capture(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case_id: &str,
) -> DbResult<ProjectionInputs> {
    Ok(ProjectionInputs {
        sources: source_inputs(connection, root, case_id)?,
        hosts: persistence_sqlite::repositories::InfrastructureNetworkFactRepo::new(connection)
            .list_host_sources(case_id)?,
    })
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

fn source_inputs(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case_id: &str,
) -> DbResult<Vec<SourceProjectionInput>> {
    let mut inputs = Vec::new();
    let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(connection);
    let case = domain::CaseId(case_id.into());
    let sources = source_kernel::source_db::ready_source_reads(connection, root, &case)
        .map_err(source_kernel::source_db::ReadySourceError::into_db_error)?;
    for item in sources {
        let (source, source_connection) =
            item.map_err(source_kernel::source_db::ReadySourceError::into_db_error)?;
        let native = persistence_source::runtime::open_source_for_read(&source_connection)?;
        let snapshot = native.snapshot();
        let read_error = |error: persistence_source::runtime::StorageRuntimeError| {
            persistence_sqlite::DbError::System(error.to_string())
        };
        inputs.push(SourceProjectionInput {
            revision: revisions.current(case_id, &source.0)?.0,
            source,
            generation: persistence_source::publication::case_projection_requested(
                &source_connection,
            )?,
            storage_generation: crate::result_query::generation_name(native.source_root())?,
            catalog_revision: native
                .catalog_cursor_revision(&snapshot)
                .map_err(read_error)?,
            artifact_revision: native
                .artifact_cursor_revision(&snapshot)
                .map_err(read_error)?,
            timeline_revision: native
                .timeline_cursor_revision(&snapshot)
                .map_err(read_error)?,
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
