mod codec;

use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::application::settings::v1 as wire, CommandError};

use crate::state::AppState;

#[tauri::command(async)]
pub fn get_app_settings(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = super::protobuf::decode::<wire::GetSettingsRequest>(&request);
    let path = state.app_settings_path().clone();
    async move {
        let result = tauri::async_runtime::spawn_blocking(move || {
            request?;
            app_services::cases::load_app_settings(&path)
                .map_err(CommandError::from_typed_service_error)
        })
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|result| result);
        Response::new(codec::get_response(result))
    }
}

#[tauri::command(async)]
pub fn save_app_settings(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let settings = super::protobuf::decode::<wire::SaveSettingsRequest>(&request)
        .and_then(codec::save_request);
    let path = state.app_settings_path().clone();
    async move {
        let result = tauri::async_runtime::spawn_blocking(move || {
            app_services::cases::save_app_settings(&path, settings?)
                .map_err(CommandError::from_typed_service_error)
        })
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|result| result);
        Response::new(codec::save_response(result))
    }
}
