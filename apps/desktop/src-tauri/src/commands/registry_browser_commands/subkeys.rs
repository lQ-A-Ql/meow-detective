use crate::state::AppState;
use app_services::analysis as registry_browser_service;
use tauri::{
    ipc::{Request, Response},
    State,
};

#[tauri::command(async)]
pub fn list_registry_subkeys(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    super::support::run_proto(
        state.inner().clone(),
        request,
        transport::registry_browser::subkeys,
        |registry, context, request| {
            registry_browser_service::list_subkeys(
                registry,
                context,
                request,
                transport::registry_browser::sizing(),
            )
        },
        transport::registry_browser::subkeys_response,
    )
}
