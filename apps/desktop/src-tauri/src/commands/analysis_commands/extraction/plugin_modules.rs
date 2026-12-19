use super::super::support::{plugin_request, run_bound_read, source_request};
use crate::state::AppState;
use app_services::analysis as analysis_service;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

#[tauri::command(async)]
pub fn list_plugin_modules(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = source_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_source_plugin_modules(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &request.data_source_id,
                        &request.result,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::plugin_modules(result))
    }
}

#[tauri::command(async)]
pub fn get_plugin_family_entries(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = plugin_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_source_plugin_family_entries(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &request.page.source.data_source_id,
                        &request.page.source.result,
                        &request.plugin_id,
                        &request.family,
                        request.page.offset,
                        request.page.limit,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::plugin_entries(result))
    }
}
