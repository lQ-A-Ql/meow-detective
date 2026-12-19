use crate::state::AppState;
use app_services::analysis as registry_browser_service;
use tauri::{
    ipc::{Request, Response},
    State,
};

#[tauri::command(async)]
pub fn search_registry_hive(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    super::support::run_proto(
        state.inner().clone(),
        request,
        transport::registry_browser::search,
        |registry, context, request| {
            registry_browser_service::search_hive(
                registry,
                context,
                request,
                transport::registry_browser::sizing(),
            )
        },
        transport::registry_browser::search_response,
    )
}
