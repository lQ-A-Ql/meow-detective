use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use domain::{structure::RunState, CaseId};
use persistence_sqlite::repositories::{
    source_capability_repo::SourceCapabilityRow, structure_run_repo::StructureRunRepo,
};

use super::{queue, ExecutableCapability, PostImportError, PostImportRuntime};

pub(super) fn wait(
    runtime: &PostImportRuntime,
    root: &Path,
    row: &SourceCapabilityRow,
    cancel: &AtomicBool,
) -> Result<(), PostImportError> {
    let task = queue::task_id(row)?;
    while runtime.tasks.is_running(&task) {
        if cancel.load(Ordering::Acquire) {
            super::cancellation::cancel(
                runtime,
                &CaseId(row.case_id.clone()),
                root,
                &row.data_source_id,
                ExecutableCapability::parse(&row.capability)
                    .ok_or(PostImportError::ExecutionFailed)?,
            )?;
            return Err(PostImportError::Cancelled);
        }
        if let Some(Err(_)) = runtime.tasks.wait_task(&task, Duration::from_millis(250)) {
            return Err(PostImportError::ExecutionFailed);
        }
    }
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    let run = StructureRunRepo::new(&connection)
        .find_by_client_key(&row.case_id, &queue::request_key(row))?
        .ok_or(PostImportError::Interrupted)?;
    match run.state {
        RunState::Succeeded => Ok(()),
        RunState::Cancelled => Err(PostImportError::Cancelled),
        RunState::Partial | RunState::Failed => Err(PostImportError::ExecutionFailed),
        _ => Err(PostImportError::Interrupted),
    }
}
