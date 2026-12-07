use app_services::case_service;
use std::time::Instant;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::cases::v1 as wire, CommandError};

use super::drain::{drain_source_tasks, preview_drain_timeout, ACTIVE_CASE_DRAIN_TIMEOUT};
use crate::state::AppState;

#[tauri::command(async)]
pub fn delete_data_source(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::super::super::protobuf::decode::<wire::DeleteDataSourceRequest>(&request)
        .and_then(|input| {
            Ok((
                super::super::transition::require_case_identity(state.inner(), &input.case_id)?,
                transport::cases::source_id(input.data_source_id)?,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((expected, source_id)) => execute(state, source_id, expected).await,
            Err(error) => Err(error),
        };
        Response::new(transport::cases::delete_source_response(result))
    }
}

async fn execute(
    app_state: AppState,
    data_source_id: String,
    expected: super::super::transition::ActiveCaseIdentity,
) -> Result<(), CommandError> {
    let _lifecycle = app_state.case_transition().await?;
    if super::super::transition::active_case_identity(&app_state)?.as_ref() != Some(&expected) {
        return Err(CommandError::conflict("Case context changed"));
    }
    let worker_state = app_state.clone();
    let worker_lifecycle = _lifecycle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _lifecycle = worker_lifecycle;
        let (db_path, case_root, case_id) = {
            let guard = worker_state
                .active_case
                .lock()
                .map_err(|e| CommandError::from_lock_error("Case", e))?;
            let active = guard.as_ref().ok_or_else(CommandError::no_active_case)?;
            (
                active.db_path(),
                active.case_root.clone(),
                active.meta.id.clone(),
            )
        };
        let timeout = ACTIVE_CASE_DRAIN_TIMEOUT;
        let drain_started = Instant::now();
        drain_source_tasks(&worker_state, &case_id.0, &data_source_id, timeout)?;
        let conn = source_kernel::connection::open_existing_case_db(&db_path)
            .map_err(source_kernel::connection::command_error_from_db)?;
        if let Err(error) = structure_runtime::structure_run_control_service::cancel_source_runs(
            &conn,
            &case_root,
            &case_id.0,
            &data_source_id,
        ) {
            worker_state
                .task_manager
                .reactivate_source(&case_id.0, &data_source_id);
            return Err(CommandError::from_typed_service_error(error));
        }
        let drained = worker_state
            .retire_preview_source(
                &case_id.0,
                &data_source_id,
                timeout.saturating_sub(drain_started.elapsed()),
            )
            .map_err(CommandError::from_service_error)?;
        if !drained {
            worker_state
                .task_manager
                .reactivate_source(&case_id.0, &data_source_id);
            let _ = worker_state.reactivate_preview_source(&case_id.0, &data_source_id);
            return Err(preview_drain_timeout(
                &case_id.0,
                &data_source_id,
                timeout,
                drain_started.elapsed(),
            ));
        }
        if let Err(error) = worker_state.cleanup_mounts_for_source(&case_id.0, &data_source_id) {
            worker_state
                .task_manager
                .reactivate_source(&case_id.0, &data_source_id);
            let _ = worker_state.reactivate_preview_source(&case_id.0, &data_source_id);
            return Err(CommandError::from_service_error(error));
        }
        app_services::evidence::clear_e01_reader_cache_for_case(&case_id.0);
        if let Err(error) = case_service::delete_data_source_in(&conn, &case_root, &data_source_id)
            .map_err(CommandError::from_typed_service_error)
        {
            worker_state
                .task_manager
                .reactivate_source(&case_id.0, &data_source_id);
            let _ = worker_state.reactivate_preview_source(&case_id.0, &data_source_id);
            return Err(error);
        }
        Ok(())
    })
    .await
    .map_err(CommandError::from_join_error)?
}
