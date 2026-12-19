use crate::state::AppState;
use app_services::analysis as registry_browser_service;
use tauri::{
    ipc::{Request, Response},
    State,
};

#[tauri::command(async)]
pub fn read_registry_value_range(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    super::support::run_proto(
        state.inner().clone(),
        request,
        transport::registry_browser::range,
        registry_browser_service::read_value_range,
        transport::registry_browser::range_response,
    )
}
