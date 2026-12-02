use std::{path::PathBuf, sync::atomic::AtomicBool, sync::Arc};

use domain::{
    structure::{RunOwner, RunState},
    CaseId, JobId,
};
use structure_runtime::{
    structure_run_control_service::{execute_and_publish, publish_job_outcome},
    structure_run_service::StructureRunExecution,
};
use transport::CommandError;

use crate::structure_run_capabilities::StructureRunCapabilityPort;

pub struct StructureImportJob {
    pub database: PathBuf,
    pub case_root: PathBuf,
    pub case_id: CaseId,
    pub job_id: JobId,
    pub owner: RunOwner,
    pub capabilities: Arc<StructureRunCapabilityPort>,
}

pub fn execute(
    job: &StructureImportJob,
    cancel: Arc<AtomicBool>,
    started: impl FnOnce(),
) -> Result<RunState, CommandError> {
    let connection = crate::connection::open_existing_case_db(&job.database)
        .map_err(crate::connection::command_error_from_db)?;
    let _group =
        match crate::import_job_coordinator::acquire_import_group_slot(&job.case_id.0, &cancel) {
            Ok(lease) => lease,
            Err(crate::import_job_coordinator::ImportGroupGateError::Cancelled) => {
                return settle_queued(&connection, job, RunState::Cancelled);
            }
            Err(crate::import_job_coordinator::ImportGroupGateError::TimedOut) => {
                settle_queued(&connection, job, RunState::Failed)?;
                return Err(CommandError::timeout("Import group admission timed out"));
            }
        };
    let jobs = persistence_sqlite::repositories::job_repo::JobRepo::new(&connection);
    if !jobs
        .start(&job.job_id)
        .map_err(crate::connection::command_error_from_db)?
    {
        return settle_queued(&connection, job, RunState::Cancelled);
    }
    started();
    execute_and_publish(StructureRunExecution {
        connection: &connection,
        case_root: &job.case_root,
        active_case_id: &job.case_id,
        owner: &job.owner,
        cancel: &cancel,
        capabilities: job.capabilities.as_ref(),
    })
    .map_err(CommandError::from_typed_service_error)
}

fn settle_queued(
    connection: &rusqlite::Connection,
    job: &StructureImportJob,
    state: RunState,
) -> Result<RunState, CommandError> {
    persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(connection)
        .transition(&job.owner, RunState::Queued, state)
        .map_err(structure_runtime::structure_run_service::StructureRunServiceError::from)
        .map_err(CommandError::from_typed_service_error)?;
    publish_job_outcome(connection, &job.case_root, &job.owner, &job.job_id, state)
        .map_err(CommandError::from_typed_service_error)?;
    Ok(state)
}
