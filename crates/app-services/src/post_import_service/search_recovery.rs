use super::{ExecutableCapability, PostImportError, PostImportRuntime, RetryOutcome};
use domain::CaseId;
use source_kernel::task_runtime::{TaskRegistrationError, TaskScope};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub fn enqueue_invalid(
    runtime: &PostImportRuntime,
    root: &Path,
    case_id: &CaseId,
) -> Result<usize, PostImportError> {
    let id = format!("search-recovery:{}", case_id.0);
    if runtime.tasks.is_running(&id) {
        return Ok(0);
    }
    let worker = runtime.clone();
    let root = root.to_owned();
    let case = case_id.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    match runtime.tasks.spawn_scoped(
        id.clone(),
        TaskScope::case(&case_id.0, &id),
        cancel,
        move || recover(&worker, &root, &case, &worker_cancel).map_err(|error| error.to_string()),
    ) {
        Ok(()) => Ok(1),
        Err(TaskRegistrationError::DuplicateTaskId(_)) => Ok(0),
        Err(error) => Err(error.into()),
    }
}

fn recover(
    runtime: &PostImportRuntime,
    root: &Path,
    case: &CaseId,
    cancel: &AtomicBool,
) -> Result<(), PostImportError> {
    let mut connection = source_kernel::source_db::open_existing_case_db(
        &source_kernel::source_db::case_db_path(root),
    )?;
    let sources =
        persistence_sqlite::repositories::DataSourceRepo::new(&connection).find_by_case(case)?;
    for source in sources {
        let source_repo = persistence_sqlite::repositories::DataSourceRepo::new(&connection);
        if !source_repo
            .find_storage(&source.id)?
            .is_some_and(|storage| storage.import_state == "ready")
        {
            continue;
        }
        if crate::search_service::publication::is_current(&connection, root, &source.id)? {
            continue;
        }
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err(PostImportError::Cancelled);
            }
            match super::queue::retry(
                runtime,
                &mut connection,
                case,
                root,
                &source.id.0,
                ExecutableCapability::Search,
            )? {
                RetryOutcome::Accepted | RetryOutcome::AlreadyActive => break,
                RetryOutcome::Full => runtime.tasks.wait_for_group_prefix(
                    &case.0,
                    super::CAPABILITY_TASK_GROUP_PREFIX,
                    cancel,
                )?,
            }
        }
    }
    Ok(())
}
