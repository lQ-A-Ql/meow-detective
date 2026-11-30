use std::time::Duration;
use transport::CommandError;

pub(super) const ACTIVE_CASE_DRAIN_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn source_task_drain_timeout(
    case_id: &str,
    data_source_id: &str,
    timeout: Duration,
    active_tasks: &[String],
) -> CommandError {
    tracing::warn!(
        case_id,
        data_source_id,
        timeout_ms = timeout.as_millis() as u64,
        ?active_tasks,
        "Data-source background tasks did not drain"
    );
    CommandError::timeout(format!(
        "Timed out waiting for data-source background tasks to stop: {}",
        active_tasks.join(", ")
    ))
}

pub(super) fn preview_drain_timeout(
    case_id: &str,
    data_source_id: &str,
    timeout: Duration,
    elapsed: Duration,
) -> CommandError {
    tracing::warn!(
        case_id,
        data_source_id,
        timeout_ms = timeout.as_millis() as u64,
        elapsed_ms = elapsed.as_millis() as u64,
        "Data-source preview reads did not drain"
    );
    CommandError::timeout("Timed out waiting for data-source preview reads to finish")
}
