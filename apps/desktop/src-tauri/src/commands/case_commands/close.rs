use app_services::case_service;
use std::time::Duration;
use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::{proto::meow::cases::v1 as wire, CommandError};

use super::transition::{active_case_identity, clear_active_case_if_matches};
use crate::{events::event_bridge, state::AppState};

const ACTIVE_CASE_DRAIN_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn drain_active_case_jobs(
    state: &AppState,
    case_id: &str,
    timeout: Duration,
) -> Result<(), CommandError> {
    let conn = state
        .get_transition_connection()
        .map_err(CommandError::from_service_error)?;
    case_service::mark_open_capabilities_cancelled(&conn, case_id)
        .map_err(CommandError::from_typed_service_error)?;
    let _ = state.task_manager.retire_case_and_drain(case_id, timeout);
    let remaining_tasks = state.task_manager.task_count_for_case(case_id);
    if remaining_tasks > 0 {
        state.task_manager.reactivate_case(case_id);
        return Err(CommandError::timeout(format!(
            "Timed out waiting for {remaining_tasks} background task(s) in the active case to stop"
        )));
    }

    match state.get_transition_connection() {
        Ok(conn) => {
            let drain = case_service::close_case_drain(&conn, case_id, timeout.as_millis() as u64)
                .map_err(CommandError::from_typed_service_error)?;
            if !drain.fully_drained {
                log_degraded_close(&drain, timeout);
                state.task_manager.reactivate_case(case_id);
                return Err(CommandError::timeout(format!(
                    "Timed out waiting for {} persisted job(s) in the active case to stop",
                    drain.pending_jobs.len()
                )));
            }
        }
        Err(error) => {
            state.task_manager.reactivate_case(case_id);
            return Err(CommandError::from_service_error(error));
        }
    }
    Ok(())
}

fn log_degraded_close(drain: &app_services::case_service::DrainResult, timeout: Duration) {
    if drain.fully_drained {
        return;
    }
    tracing::warn!(
        "Degraded case close - {} job(s) did not drain within {}ms: {:?}",
        drain.pending_jobs.len(),
        timeout.as_millis(),
        drain.pending_jobs,
    );
    for warning in &drain.warnings {
        tracing::warn!("{}", warning);
    }
}

#[tauri::command(async)]
pub fn close_case(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::super::protobuf::decode::<wire::CloseCaseRequest>(&request)
        .and_then(|input| super::transition::require_case_identity(state.inner(), &input.case_id));
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok(expected) => execute(state, app, expected).await,
            Err(error) => Err(error),
        };
        Response::new(transport::cases::close_response(result))
    }
}

async fn execute(
    app_state: AppState,
    app: AppHandle,
    expected: super::transition::ActiveCaseIdentity,
) -> Result<(), CommandError> {
    let _lifecycle = app_state.case_transition().await?;
    let timeout = ACTIVE_CASE_DRAIN_TIMEOUT;
    let identity = active_case_identity(&app_state)?.ok_or_else(CommandError::no_active_case)?;
    if identity != expected {
        return Err(CommandError::conflict("Case context changed"));
    }
    drain_active_case_jobs(&app_state, &identity.case_id, timeout)?;
    let drained = app_state
        .retire_preview_case(&identity.case_id, timeout)
        .map_err(CommandError::from_service_error)?;
    if !drained {
        app_state.task_manager.reactivate_case(&identity.case_id);
        let _ = app_state.reactivate_preview_case(&identity.case_id);
        return Err(CommandError::timeout(
            "Timed out waiting for active preview reads to finish",
        ));
    }
    if let Err(error) = app_state.cleanup_mounts_for_case(&identity.case_id) {
        app_state.task_manager.reactivate_case(&identity.case_id);
        let _ = app_state.reactivate_preview_case(&identity.case_id);
        return Err(CommandError::from_service_error(error));
    }

    if !clear_active_case_if_matches(&app_state, &identity)? {
        app_state.task_manager.reactivate_case(&identity.case_id);
        let _ = app_state.reactivate_preview_case(&identity.case_id);
        return Err(CommandError::conflict(
            "Active case changed while it was being closed",
        ));
    }

    app_services::evidence::clear_e01_reader_cache_for_case(&identity.case_id);
    event_bridge::emit_case_closed(&app, &identity.case_id);
    Ok(())
}
