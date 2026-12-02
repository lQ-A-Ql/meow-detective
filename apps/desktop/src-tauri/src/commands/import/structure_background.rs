use std::{path::PathBuf, sync::atomic::AtomicBool, sync::Arc};

use domain::{
    structure::{RunOwner, RunState},
    CaseId, JobId,
};
use structure_runtime::structure_run_service::{execute_structure_run, StructureRunExecution};
use tauri::AppHandle;
use transport::CommandError;

use crate::events::event_bridge;

pub(super) struct StructureImportJob {
    pub database: PathBuf,
    pub case_root: PathBuf,
    pub case_id: CaseId,
    pub job_id: JobId,
    pub owner: RunOwner,
    pub capabilities: Arc<app_services::structure_run_capabilities::StructureRunCapabilityPort>,
}

pub(super) fn execute(
    job: StructureImportJob,
    cancel: Arc<AtomicBool>,
    app: Option<AppHandle>,
) -> Result<(), CommandError> {
    let connection = app_services::connection::open_existing_case_db(&job.database)
        .map_err(app_services::connection::command_error_from_db)?;
    let _group = match app_services::import_job_coordinator::acquire_import_group_slot(
        &job.case_id.0,
        &cancel,
    ) {
        Ok(lease) => lease,
        Err(app_services::import_job_coordinator::ImportGroupGateError::Cancelled) => {
            settle_queued(&connection, &job, app.as_ref(), RunState::Cancelled)?;
            return Ok(());
        }
        Err(app_services::import_job_coordinator::ImportGroupGateError::TimedOut) => {
            settle_queued(&connection, &job, app.as_ref(), RunState::Failed)?;
            return Err(CommandError::timeout("Import group admission timed out"));
        }
    };
    let jobs = persistence_sqlite::repositories::job_repo::JobRepo::new(&connection);
    if !jobs
        .start(&job.job_id)
        .map_err(app_services::connection::command_error_from_db)?
    {
        settle_queued(&connection, &job, app.as_ref(), RunState::Cancelled)?;
        return Ok(());
    }
    if let Some(app) = &app {
        event_bridge::emit_job_started(app, &job.job_id.0, "Import started");
    }
    let outcome = execute_structure_run(StructureRunExecution {
        connection: &connection,
        case_root: &job.case_root,
        active_case_id: &job.case_id,
        owner: &job.owner,
        cancel: &cancel,
        capabilities: job.capabilities.as_ref(),
    });
    match outcome {
        Ok(state) => publish_outcome(&connection, &job, app.as_ref(), state),
        Err(error) => {
            jobs.fail_interrupted(&job.job_id, "Import execution interrupted")
                .map_err(app_services::connection::command_error_from_db)?;
            if let Some(app) = &app {
                event_bridge::emit_job_failed(app, &job.job_id.0, "Import failed");
            }
            Err(CommandError::from_typed_service_error(error))
        }
    }
}

fn settle_queued(
    connection: &rusqlite::Connection,
    job: &StructureImportJob,
    app: Option<&AppHandle>,
    state: RunState,
) -> Result<(), CommandError> {
    persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(connection)
        .transition(&job.owner, RunState::Queued, state)
        .map_err(structure_runtime::structure_run_service::StructureRunServiceError::from)
        .map_err(CommandError::from_typed_service_error)?;
    publish_outcome(connection, job, app, state)
}

fn publish_outcome(
    connection: &rusqlite::Connection,
    job: &StructureImportJob,
    app: Option<&AppHandle>,
    state: RunState,
) -> Result<(), CommandError> {
    structure_runtime::structure_import_service::publish_import_outcome(
        connection,
        &job.case_root,
        &job.owner,
        state,
    )
    .map_err(CommandError::from_typed_service_error)?;
    if let Some(app) = app {
        match state {
            RunState::Succeeded | RunState::Partial => {
                event_bridge::emit_job_completed(app, &job.job_id.0, "Import completed");
            }
            RunState::Cancelled => {
                event_bridge::emit_job_cancelled(app, &job.job_id.0, "Import cancelled");
            }
            _ => event_bridge::emit_job_failed(app, &job.job_id.0, "Import failed"),
        }
    }
    Ok(())
}
