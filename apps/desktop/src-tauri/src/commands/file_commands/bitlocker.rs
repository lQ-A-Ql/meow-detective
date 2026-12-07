use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};

mod catalog;
mod credentials;
mod dictionary;
mod memory;
mod persistence;
mod support;

pub use catalog::import_unlocked_bitlocker_catalog;
pub use dictionary::{
    cancel_bitlocker_dictionary_attack, get_bitlocker_dictionary_attack_status,
    start_bitlocker_dictionary_attack,
};
pub use memory::unlock_bitlocker_with_memory_image;
pub use persistence::{forget_persisted_bitlocker_key, restore_persisted_bitlocker_key};

#[tauri::command(async)]
pub fn inspect_bitlocker_volume(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = support::volume_request(&request);
    let state = state.inner().clone();
    async move {
        Response::new(transport::bitlocker::volume_response(
            support::execute(
                state,
                decoded,
                false,
                app_services::bitlocker_service::VolumeOperation::Inspect,
            )
            .await,
        ))
    }
}

#[tauri::command(async)]
pub fn lock_bitlocker_volume(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = support::volume_request(&request);
    let state = state.inner().clone();
    async move {
        Response::new(transport::bitlocker::volume_response(
            support::execute(
                state,
                decoded,
                true,
                app_services::bitlocker_service::VolumeOperation::Lock,
            )
            .await,
        ))
    }
}

#[tauri::command(async)]
pub fn unlock_bitlocker_with_password(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = credentials::request(&request);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(input) => credentials::execute(state, input, false).await,
            Err(error) => Err(error),
        };
        Response::new(transport::bitlocker::volume_response(result))
    }
}

#[tauri::command(async)]
pub fn unlock_bitlocker_with_recovery_password(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = credentials::request(&request);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(input) => credentials::execute(state, input, true).await,
            Err(error) => Err(error),
        };
        Response::new(transport::bitlocker::volume_response(result))
    }
}
