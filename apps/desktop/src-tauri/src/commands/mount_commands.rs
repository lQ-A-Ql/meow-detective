use source_reconstruction::mount_service::{
    record_image_unmount_audit, record_logical_mount_audit,
};
use tauri::State;
use transport::{commands::MountImageRequestDto, dto::MountStatusDto, CommandError};

use crate::{mount_registry::MountRegistryError, state::AppState};

mod physical;

pub use physical::mount_physical_image;

#[tauri::command]
pub async fn mount_image(
    state: State<'_, AppState>,
    request: MountImageRequestDto,
) -> Result<MountStatusDto, CommandError> {
    request.validate().map_err(CommandError::invalid_input)?;
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let connection = app_state
            .get_connection()
            .map_err(CommandError::from_service_error)?;
        let active = crate::commands::command_support::require_active_case(&app_state)?;
        let registry = app_state.mount_registry.clone();
        let data_source_id = domain::DataSourceId(request.data_source_id.clone());
        let status = registry
            .mount(
                &connection,
                &active.case_root,
                &active.meta.id,
                &data_source_id,
                request.partition_index as usize,
                request.mount_point.as_deref(),
            )
            .map_err(CommandError::from_typed_service_error)?;
        if let Err(error) = record_logical_mount_audit(&connection, &active.meta.id, &status) {
            if let Err(cleanup_error) = registry.unmount(&status.target.mount_id) {
                tracing::error!(
                    error = %cleanup_error,
                    mount_id = %status.target.mount_id,
                    "Failed to roll back an unaudited image mount"
                );
            }
            return Err(CommandError::from_typed_service_error(error));
        }
        Ok(status)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

#[tauri::command]
pub async fn unmount_image(
    state: State<'_, AppState>,
    mount_id: String,
) -> Result<(), CommandError> {
    if mount_id.trim().is_empty() {
        return Err(CommandError::invalid_input("mount id is required"));
    }
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let connection = app_state
            .get_connection()
            .map_err(CommandError::from_service_error)?;
        let active = crate::commands::command_support::require_active_case(&app_state)?;
        let physical = is_physical_mount_id(&mount_id);
        let status = if physical {
            app_state
                .physical_mount_registry
                .status(&mount_id)
                .map_err(CommandError::from_typed_service_error)?
        } else {
            app_state
                .mount_registry
                .status(&mount_id)
                .map_err(CommandError::from_typed_service_error)?
        };
        record_image_unmount_audit(&connection, &active.meta.id, &status)
            .map_err(CommandError::from_typed_service_error)?;
        if physical {
            app_state
                .physical_mount_registry
                .unmount(&mount_id)
                .map_err(CommandError::from_typed_service_error)
        } else {
            app_state
                .mount_registry
                .unmount(&mount_id)
                .map_err(CommandError::from_typed_service_error)
        }
    })
    .await
    .map_err(CommandError::from_join_error)?
}

#[tauri::command]
pub async fn get_mount_status(
    state: State<'_, AppState>,
    mount_id: String,
) -> Result<MountStatusDto, CommandError> {
    if mount_id.trim().is_empty() {
        return Err(CommandError::invalid_input("mount id is required"));
    }
    let logical_registry = state.inner().mount_registry.clone();
    let physical_registry = state.inner().physical_mount_registry.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if is_physical_mount_id(&mount_id) {
            physical_registry
                .status(&mount_id)
                .map_err(CommandError::from_typed_service_error)
        } else {
            logical_registry
                .status(&mount_id)
                .map_err(CommandError::from_typed_service_error)
        }
    })
    .await
    .map_err(CommandError::from_join_error)?
}

#[tauri::command]
pub async fn list_mounts(state: State<'_, AppState>) -> Result<Vec<MountStatusDto>, CommandError> {
    let logical_registry = state.inner().mount_registry.clone();
    let physical_registry = state.inner().physical_mount_registry.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut mounts = logical_registry
            .list()
            .map_err(|error: MountRegistryError| CommandError::from_typed_service_error(error))?;
        mounts.extend(
            physical_registry
                .list()
                .map_err(CommandError::from_typed_service_error)?,
        );
        mounts.sort_by(|left, right| left.target.mount_id.cmp(&right.target.mount_id));
        Ok(mounts)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

fn is_physical_mount_id(mount_id: &str) -> bool {
    mount_id.starts_with("physical-")
}
