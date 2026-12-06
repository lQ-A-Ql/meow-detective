use std::{path::PathBuf, sync::atomic::AtomicBool, sync::Arc};

use domain::{
    structure::{RunOwner, RunState},
    CaseId, JobId,
};
use structure_runtime::{
    structure_run_control_service::execute_and_publish,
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
    pub cancellation: Option<source_kernel::task_runtime::TaskCancellationScope>,
}

pub fn execute(
    job: &StructureImportJob,
    cancel: Arc<AtomicBool>,
    started: impl FnOnce(),
) -> Result<RunState, CommandError> {
    let connection = source_kernel::connection::open_existing_case_db(&job.database)
        .map_err(source_kernel::connection::command_error_from_db)?;
    execute_and_publish(
        StructureRunExecution {
            connection: &connection,
            case_root: &job.case_root,
            active_case_id: &job.case_id,
            owner: &job.owner,
            cancel: &cancel,
            capabilities: job.capabilities.as_ref(),
        },
        job.cancellation.clone(),
        started,
    )
    .map_err(CommandError::from_typed_service_error)
}
