use crate::state::AppState;
use std::time::Duration;
use transport::CommandError;

pub(super) const ACTIVE_CASE_DRAIN_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn drain_source_tasks(
    state: &AppState,
    case_id: &str,
    source_id: &str,
    timeout: Duration,
) -> Result<(), CommandError> {
    let case_wide_tasks = state.task_manager.task_count_for_case_wide(case_id);
    if case_wide_tasks > 0 {
        return Err(CommandError::conflict(format!(
            "Cannot delete data source while {case_wide_tasks} case-level import task(s) are running. Cancel or wait for imports to finish first."
        )));
    }
    state
        .task_manager
        .retire_source_and_drain(case_id, source_id, timeout);
    let running = state
        .task_manager
        .active_task_ids_for_data_source(case_id, source_id);
    if !running.is_empty() {
        state.task_manager.reactivate_source(case_id, source_id);
        return Err(source_task_drain_timeout(
            case_id, source_id, timeout, &running,
        ));
    }
    Ok(())
}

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
