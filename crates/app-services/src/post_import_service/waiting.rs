use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use domain::structure::RunState;
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::repositories::StructureRunRepo;

use super::{PostImportError, PostImportRuntime};

pub(super) fn wait(
    runtime: &PostImportRuntime,
    root: &Path,
    run: &RunRecord,
    cancel: &AtomicBool,
) -> Result<(), PostImportError> {
    let task = run
        .registration
        .job_id
        .as_deref()
        .ok_or(PostImportError::Interrupted)?;
    while runtime.tasks.is_running(task) {
        if cancel.load(Ordering::Acquire) {
            let mut connection = source_kernel::source_db::open_existing_case_db(
                &source_kernel::source_db::case_db_path(root),
            )?;
            super::cancellation::cancel_run(runtime, &mut connection, root, run)?;
            return Err(PostImportError::Cancelled);
        }
        let _ = runtime.tasks.wait_task(task, Duration::from_millis(250));
    }
    let connection = source_kernel::source_db::open_existing_case_read_only(
        &source_kernel::source_db::case_db_path(root),
    )?;
    let attempt = StructureRunRepo::new(&connection)
        .get_attempt(run.key(), &run.registration.owner.attempt_id)?
        .ok_or(PostImportError::Interrupted)?;
    if attempt.owner != run.registration.owner {
        return Err(PostImportError::Interrupted);
    }
    match attempt.state {
        RunState::Succeeded => Ok(()),
        RunState::Cancelled => Err(PostImportError::Cancelled),
        RunState::Partial | RunState::Failed => Err(PostImportError::ExecutionFailed),
        _ => Err(PostImportError::Interrupted),
    }
}
