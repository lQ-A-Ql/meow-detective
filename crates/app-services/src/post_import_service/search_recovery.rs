use super::{ExecutableCapability, PostImportError, PostImportRuntime, RetryOutcome};
use domain::{CaseId, DataSourceId};
use persistence_sqlite::repositories::SourceRevisionRepo;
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
    let captured_version = crate::result_query::database_version(&connection)?;
    let sources = SourceRevisionRepo::new(&connection).ready_captures(case)?;
    for source in sources {
        let id = DataSourceId(source.source.source_id.clone());
        let mut waited = false;
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err(PostImportError::Cancelled);
            }
            if (waited || captured_version != crate::result_query::database_version(&connection)?)
                && !SourceRevisionRepo::new(&connection).is_ready_capture(&source)?
            {
                break;
            }
            // The index may have been published while this task waited for capacity.
            let current = crate::search_service::publication::is_current(&connection, root, &id);
            if current.is_err()
                && !SourceRevisionRepo::new(&connection).is_ready_capture(&source)?
            {
                break;
            }
            if current? {
                break;
            }
            match super::queue::retry(
                runtime,
                &mut connection,
                case,
                root,
                &id.0,
                ExecutableCapability::Search,
                Some(&source),
            ) {
                Ok(RetryOutcome::Accepted | RetryOutcome::AlreadyActive) => break,
                Err(PostImportError::Search(crate::search_service::SearchError::InputChanged)) => {
                    break
                }
                Err(error) => return Err(error),
                Ok(RetryOutcome::Full) => {
                    runtime.tasks.wait_for_group_prefix(
                        &case.0,
                        super::CAPABILITY_TASK_GROUP_PREFIX,
                        cancel,
                    )?;
                    waited = true;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/search_recovery.rs"]
mod tests;
