use crate::state::AppState;
use app_services::analysis as registry_browser_service;
use tauri::{
    ipc::{Request, Response},
    State,
};

#[tauri::command(async)]
pub fn close_registry_hive(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    super::support::run_proto(
        state.inner().clone(),
        request,
        transport::registry_browser::close,
        |registry, ctx, request| {
            registry_browser_service::close_hive(registry, &ctx.case_id.0, request)
        },
        |result| transport::registry_browser::close_response(result.map(|()| true)),
    )
}
