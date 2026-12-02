use std::{path::Path, sync::atomic::AtomicBool};

use domain::CaseId;
use persistence_sqlite::repositories::{
    capability_execution_repo::{CapabilityExecutionRepo, CapabilityQueueOutcome},
    source_capability_repo::{SourceCapabilityRepo, SourceCapabilityRow},
};
use source_kernel::task_runtime::TaskPriority;

use super::{ExecutableCapability, PostImportError, PostImportRuntime, RetryOutcome};

pub(super) fn family(case: &str, source: &str, kind: ExecutableCapability) -> String {
    format!(
        "{}{case}|{source}|{}",
        super::CAPABILITY_TASK_GROUP_PREFIX,
        kind.wire()
    )
}

pub(super) fn request_key(row: &SourceCapabilityRow) -> String {
    format!(
        "source-processing:{}:{}:{}",
        row.data_source_id, row.capability, row.revision
    )
}

pub(super) fn task_id(row: &SourceCapabilityRow) -> Result<String, PostImportError> {
    let kind =
        ExecutableCapability::parse(&row.capability).ok_or(PostImportError::ExecutionFailed)?;
    Ok(format!(
        "{}|{}",
        family(&row.case_id, &row.data_source_id, kind),
        row.revision
    ))
}

pub(super) fn pending(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
) -> Result<usize, PostImportError> {
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    let mut accepted = 0;
    for row in SourceCapabilityRepo::new(&connection).list_pending(&case.0)? {
        if ExecutableCapability::parse(&row.capability).is_some()
            && super::submission::enqueue(runtime, root, row, TaskPriority::Background)?
        {
            accepted += 1;
        }
    }
    Ok(accepted)
}

pub(super) fn retry(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
) -> Result<RetryOutcome, PostImportError> {
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    match CapabilityExecutionRepo::new(&connection).queue_retry(&case.0, source, kind.wire())? {
        CapabilityQueueOutcome::AlreadyActive => Ok(RetryOutcome::AlreadyActive),
        CapabilityQueueOutcome::Full => Ok(RetryOutcome::Full),
        CapabilityQueueOutcome::Queued(row) => {
            super::submission::enqueue(runtime, root, *row, TaskPriority::Interactive)?;
            Ok(RetryOutcome::Accepted)
        }
    }
}

pub(super) fn request_and_wait(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
    cancel: &AtomicBool,
) -> Result<(), PostImportError> {
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    let row = match CapabilityExecutionRepo::new(&connection).queue_retry(
        &case.0,
        source,
        kind.wire(),
    )? {
        CapabilityQueueOutcome::Queued(row) => *row,
        CapabilityQueueOutcome::AlreadyActive => SourceCapabilityRepo::new(&connection)
            .get(&case.0, source, kind.wire())?
            .ok_or(PostImportError::Interrupted)?,
        CapabilityQueueOutcome::Full => return Err(PostImportError::QueueFull),
    };
    let task = task_id(&row)?;
    if row.state == "running" && !runtime.tasks.is_running(&task) {
        return Err(PostImportError::AlreadyActive);
    }
    if matches!(row.state.as_str(), "pending" | "queued") {
        super::submission::enqueue(runtime, root, row.clone(), TaskPriority::Interactive)?;
    }
    super::waiting::wait(runtime, root, &row, cancel)
}
