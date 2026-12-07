mod codec;

use app_services::evidence::EvidenceService;
use domain::evidence_io::{BoundFileRange, FileRangeRequest};
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::viewer::v1 as wire, CommandError};

use crate::state::AppState;

use super::support::run_read_case_command;

#[tauri::command(async)]
pub fn open_file_handle_request(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = codec::decode::<wire::OpenFileHandleRequest>(request.body())
        .and_then(transport::viewer::open_request);
    let app_state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((file_ref, expected)) => {
                let evidence = EvidenceService::new(
                    app_state.preview_runtime.clone(),
                    app_state.bitlocker_runtime.clone(),
                );
                run_read_case_command(app_state, move |connection, active| {
                    evidence
                        .open(
                            connection,
                            &active.case_root,
                            &active.meta.id,
                            &file_ref,
                            expected.as_ref(),
                        )
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::viewer::opened_response(result))
    }
}

#[tauri::command]
pub fn close_file_handle(state: State<'_, AppState>, request: Request<'_>) -> Response {
    let result = codec::decode::<wire::CloseFileHandleRequest>(request.body())
        .and_then(|request| close_for_state(state.inner(), &request.handle_id));
    Response::new(transport::viewer::closed_response(result))
}

fn close_for_state(state: &AppState, handle_id: &str) -> Result<bool, CommandError> {
    if handle_id.trim().is_empty() {
        return Err(transport::viewer::invalid_request("handleId is required"));
    }
    let active = crate::commands::command_support::require_active_case(state)?;
    EvidenceService::new(
        state.preview_runtime.clone(),
        state.bitlocker_runtime.clone(),
    )
    .close(&active.meta.id, handle_id)
    .map_err(CommandError::from_typed_service_error)
}

#[tauri::command(async)]
pub fn read_file_range(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = codec::decode::<wire::ReadFileRangeRequest>(request.body())
        .map(transport::viewer::range_request);
    let app_state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(request) => tauri::async_runtime::spawn_blocking(move || {
                read_file_range_for_state(&app_state, &request)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|result| result),
            Err(error) => Err(error),
        };
        Response::new(transport::viewer::range_response(result))
    }
}

pub(super) fn read_file_range_for_state(
    state: &AppState,
    request: &FileRangeRequest,
) -> Result<BoundFileRange, CommandError> {
    let active = crate::commands::command_support::require_active_case(state)?;
    EvidenceService::new(
        state.preview_runtime.clone(),
        state.bitlocker_runtime.clone(),
    )
    .read(&active.meta.id, request)
    .map_err(CommandError::from_typed_service_error)
}
