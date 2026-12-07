use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};

#[tauri::command(async)]
pub fn restore_persisted_bitlocker_key(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::support::volume_request(&request);
    let state = state.inner().clone();
    async move {
        Response::new(transport::bitlocker::volume_response(
            super::support::execute(
                state,
                decoded,
                true,
                app_services::bitlocker_service::VolumeOperation::Restore,
            )
            .await,
        ))
    }
}

#[tauri::command(async)]
pub fn forget_persisted_bitlocker_key(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::support::volume_request(&request);
    let state = state.inner().clone();
    async move {
        Response::new(transport::bitlocker::volume_response(
            super::support::execute(
                state,
                decoded,
                true,
                app_services::bitlocker_service::VolumeOperation::Forget,
            )
            .await,
        ))
    }
}
