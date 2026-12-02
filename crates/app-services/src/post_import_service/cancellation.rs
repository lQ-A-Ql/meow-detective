use std::path::Path;

use domain::{structure::RunState, CaseId};
use persistence_sqlite::repositories::{
    source_capability_repo::{SourceCapabilityRepo, SourceCapabilityRow},
    structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
    structure_run_repo::StructureRunRepo,
};

use super::{queue, ExecutableCapability, PostImportError, PostImportRuntime};

pub(super) fn cancel(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
) -> Result<bool, PostImportError> {
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    let Some(row) = SourceCapabilityRepo::new(&connection).get(&case.0, source, kind.wire())?
    else {
        return Ok(false);
    };
    if !matches!(row.state.as_str(), "pending" | "queued" | "running") {
        return Ok(false);
    }
    let runs = StructureRunRepo::new(&connection);
    if let Some(run) = runs.find_by_client_key(&case.0, &queue::request_key(&row))? {
        if matches!(run.state, RunState::Queued | RunState::Running) {
            StructureRunControlRepo::new(&connection)
                .cancel(&run.registration.owner, &RunControlScope::Run)?;
        }
        runtime.tasks.cancel(&queue::task_id(&row)?);
        if !runtime.tasks.is_running(&queue::task_id(&row)?) {
            let current = runs
                .get(&run.registration.owner.key)?
                .ok_or(PostImportError::Interrupted)?;
            if current.state == RunState::Queued {
                runs.transition(
                    &current.registration.owner,
                    RunState::Queued,
                    RunState::Cancelled,
                )?;
                structure_runtime::structure_import_service::publish_import_outcome(
                    &connection,
                    root,
                    &current.registration.owner,
                    RunState::Cancelled,
                )?;
            }
        }
    }
    cancel_row(&connection, &row)
}

pub(super) fn cancel_row(
    connection: &rusqlite::Connection,
    row: &SourceCapabilityRow,
) -> Result<bool, PostImportError> {
    let transaction = connection
        .unchecked_transaction()
        .map_err(persistence_sqlite::DbError::from)?;
    let rows = SourceCapabilityRepo::new(&transaction);
    let Some(mut current) = rows.get(&row.case_id, &row.data_source_id, &row.capability)? else {
        return Ok(false);
    };
    if current.revision != row.revision
        || !matches!(current.state.as_str(), "pending" | "queued" | "running")
    {
        return Ok(false);
    }
    current.state = "cancelled".into();
    current.revision = current
        .revision
        .checked_add(1)
        .ok_or(PostImportError::Interrupted)?;
    current.phase = None;
    current.detail = Some("Source processing cancelled".into());
    current.error_code = None;
    current.derived = 0;
    current.updated_at = chrono::Utc::now().to_rfc3339();
    rows.upsert(&current)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(true)
}
