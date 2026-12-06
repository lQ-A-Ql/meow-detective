use app_services::evidence::EvidenceService;
use tauri::State;
use transport::{dto::NtfsTechnicalFileDto, CommandError};

use crate::state::AppState;

/// Load the bounded NTFS technical inspector for an active-case file.
#[tauri::command]
pub async fn inspect_ntfs_file(
    state: State<'_, AppState>,
    file_id: String,
) -> Result<NtfsTechnicalFileDto, CommandError> {
    if file_id.trim().is_empty() {
        return Err(CommandError::invalid_input("fileId is required"));
    }
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let connection = crate::commands::command_support::get_case_read_connection(&app_state)?;
        let active = crate::commands::command_support::require_active_case(&app_state)?;
        EvidenceService::new(
            app_state.preview_runtime.clone(),
            app_state.bitlocker_runtime.clone(),
        )
        .ntfs(&connection, &active.case_root, &active.meta.id, &file_id)
        .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
