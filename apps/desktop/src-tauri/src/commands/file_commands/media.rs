use crate::state::AppState;
use app_services::evidence::EvidenceService;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

#[tauri::command(async)]
pub fn get_media_url(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::preview::execution::request(&request);
    let state = state.inner().clone();
    let active = crate::state::case_access::require_active_case(&state);
    async move {
        let result = match decoded.and_then(|handle| Ok((handle, active?))) {
            Ok((handle, active)) => tauri::async_runtime::spawn_blocking(move || {
                EvidenceService::new(
                    state.preview_runtime().clone(),
                    state.bitlocker_runtime().clone(),
                )
                .media_preview(&active.meta.id, &handle)
                .map_err(CommandError::from_typed_service_error)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|result| result),
            Err(error) => Err(error),
        };
        Response::new(transport::preview::content::media_response(result))
    }
}
