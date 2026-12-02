use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{structure::RunState, CaseId};
use persistence_sqlite::repositories::{
    structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
    structure_run_repo::{RunRecord, StructureRunRepo},
};

use super::{worker, ExecutableCapability, PostImportError, PostImportRuntime};

pub(super) fn cancel(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
) -> Result<bool, PostImportError> {
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    let Some(run) = StructureRunRepo::new(&connection).find_processing_run(
        &case.0,
        source,
        kind.selection().profile_id(),
        true,
    )?
    else {
        return Ok(false);
    };
    cancel_run(runtime, root, &run)
}

pub(super) fn cancel_run(
    runtime: &PostImportRuntime,
    root: &Path,
    run: &RunRecord,
) -> Result<bool, PostImportError> {
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    let runs = StructureRunRepo::new(&connection);
    let current = runs.get(run.key())?.ok_or(PostImportError::Interrupted)?;
    if current.registration.owner != run.registration.owner
        || !matches!(current.state, RunState::Queued | RunState::Running)
    {
        return Ok(false);
    }
    let work = worker::Work::new(runtime, root, &current)?;
    StructureRunControlRepo::new(&connection).cancel(&work.owner, &RunControlScope::Run)?;
    runtime.tasks.cancel(&work.job.0);
    if !runtime.tasks.is_running(&work.job.0) {
        let current = runs.get(run.key())?.ok_or(PostImportError::Interrupted)?;
        if current.registration.owner == work.owner && current.state == RunState::Queued {
            worker::run(work, Arc::new(AtomicBool::new(true)))?;
        } else if current.state == RunState::Running {
            return Err(PostImportError::Interrupted);
        }
    }
    Ok(true)
}
