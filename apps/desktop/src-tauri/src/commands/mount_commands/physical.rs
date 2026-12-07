use source_reconstruction::mount_service::record_physical_mount_audit;
use tauri::State;
use transport::{commands::MountPhysicalImageRequestDto, dto::MountStatusDto, CommandError};

use crate::state::AppState;

#[tauri::command]
pub async fn mount_physical_image(
    state: State<'_, AppState>,
    request: MountPhysicalImageRequestDto,
) -> Result<MountStatusDto, CommandError> {
    request.validate().map_err(CommandError::invalid_input)?;
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let connection = app_state
            .get_connection()
            .map_err(CommandError::from_service_error)?;
        let active = crate::commands::command_support::require_active_case(&app_state)?;
        let data_source_id = domain::DataSourceId(request.data_source_id.clone());
        let registry = app_state.physical_mount_registry.clone();
        let status = registry
            .mount(
                &connection,
                &active.case_root,
                &active.meta.id,
                &data_source_id,
            )
            .map_err(CommandError::from_typed_service_error)?;
        let audit = registry
            .binding(&status.target.mount_id)
            .map_err(CommandError::from_typed_service_error)
            .and_then(|binding| {
                record_physical_mount_audit(&connection, &active.meta.id, &status, &binding)
                    .map_err(CommandError::from_typed_service_error)
            });
        if let Err(error) = audit {
            if let Err(cleanup_error) = registry.unmount(&status.target.mount_id) {
                tracing::error!(
                    error = %cleanup_error,
                    mount_id = %status.target.mount_id,
                    "Failed to roll back an unaudited physical image mount"
                );
            }
            return Err(error);
        }
        Ok(status)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
