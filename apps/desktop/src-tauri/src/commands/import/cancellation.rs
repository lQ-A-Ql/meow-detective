//! Import cancellation command and shared cancellation state helpers.

use domain::import::{CancellationState, JobCancellation};
use tauri::AppHandle;
use transport::CommandError;

use crate::events::event_bridge;
use crate::state::AppState;

/// Tauri command: Cancel an in-progress import job.
pub async fn cancel_import(
    app_state: AppState,
    app: AppHandle,
    job_id: String,
) -> Result<bool, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let active = crate::state::case_access::require_active_case(&app_state)?;
        let conn =
            source_kernel::connection::open_existing_case_db(&active.case_root.join("app.db"))
                .map_err(CommandError::from_typed_service_error)?;
        if !app_state.task_manager().is_running(&job_id) {
            return Err(CommandError::not_found("Job"));
        }
        let changed = app_services::import::ImportService::new()
            .cancel(&conn, &active.meta.id, &domain::JobId(job_id.clone()))
            .map_err(CommandError::from_typed_service_error)?;
        if !changed {
            return Ok(false);
        }
        app_state.task_manager().cancel(&job_id);
        event_bridge::emit_job_cancellation(
            &app,
            &job_cancellation_dto(
                &job_id,
                CancellationState::Requested,
                false,
                "Cancel requested by user",
            ),
        );
        Ok(true)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

pub(crate) fn job_cancellation_dto(
    job_id: &str,
    state: CancellationState,
    safe_to_close: bool,
    detail: &str,
) -> JobCancellation {
    let now = chrono::Utc::now().to_rfc3339();
    JobCancellation {
        job_id: job_id.to_string(),
        requested_at: Some(now.clone()),
        acknowledged_at: matches!(
            state,
            CancellationState::Acknowledged
                | CancellationState::Draining
                | CancellationState::Cancelled
                | CancellationState::TimedOut
        )
        .then_some(now),
        state,
        safe_to_close,
        detail: detail.to_string(),
    }
}
