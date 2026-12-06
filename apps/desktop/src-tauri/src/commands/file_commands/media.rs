use app_services::evidence::EvidenceService;
use tauri::State;
use transport::{
    dto::{MediaPreviewModeDto, MediaRangeRequestDto, MediaRangeResponseDto, MediaUrlDto},
    CommandError,
};

use crate::state::AppState;

/// Get a bounded media URL for video/audio playback.
#[tauri::command]
pub async fn get_media_url(
    state: State<'_, AppState>,
    file_id: String,
) -> Result<MediaUrlDto, CommandError> {
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let connection = crate::commands::command_support::get_case_read_connection(&app_state)?;
        media_data_url_for_file(&app_state, &connection, &file_id)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

/// Read a bounded raw byte range for media preview.
#[tauri::command]
pub async fn read_media_range(
    state: State<'_, AppState>,
    mut request: MediaRangeRequestDto,
) -> Result<MediaRangeResponseDto, CommandError> {
    request.validate().map_err(CommandError::invalid_input)?;
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let connection = crate::commands::command_support::get_case_read_connection(&app_state)?;
        media_range_for_file(&app_state, &connection, &request)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

pub(super) fn media_data_url_for_file(
    state: &AppState,
    connection: &rusqlite::Connection,
    file_id: &str,
) -> Result<MediaUrlDto, CommandError> {
    let active = crate::commands::command_support::require_active_case(state)?;
    let url = EvidenceService::new(
        state.preview_runtime.clone(),
        state.bitlocker_runtime.clone(),
    )
    .media_url(connection, &active.case_root, &active.meta.id, file_id)
    .map_err(CommandError::from_typed_service_error)?;
    if url.mode != MediaPreviewModeDto::Protocol {
        return Ok(url);
    }
    Ok(MediaUrlDto {
        url: url
            .handle_id
            .as_deref()
            .map(crate::media_protocol::media_protocol_url),
        ..url
    })
}

pub(super) fn media_range_for_file(
    state: &AppState,
    connection: &rusqlite::Connection,
    request: &MediaRangeRequestDto,
) -> Result<MediaRangeResponseDto, CommandError> {
    let active = crate::commands::command_support::require_active_case(state)?;
    EvidenceService::new(
        state.preview_runtime.clone(),
        state.bitlocker_runtime.clone(),
    )
    .read_media(connection, &active.case_root, &active.meta.id, request)
    .map_err(CommandError::from_typed_service_error)
}
