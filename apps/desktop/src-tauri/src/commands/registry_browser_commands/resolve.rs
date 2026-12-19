use crate::state::AppState;
use app_services::analysis as registry_browser_service;
use tauri::{
    ipc::{Request, Response},
    State,
};

#[tauri::command(async)]
pub fn resolve_registry_key(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    super::support::run_proto(
        state.inner().clone(),
        request,
        transport::registry_browser::resolve_key,
        registry_browser_service::resolve_key,
        transport::registry_browser::key_response,
    )
}
