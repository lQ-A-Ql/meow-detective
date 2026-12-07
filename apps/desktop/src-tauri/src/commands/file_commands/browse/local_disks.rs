use transport::{dto::LocalDiskDto, CommandError};

#[tauri::command]
pub async fn list_local_disks() -> Result<Vec<LocalDiskDto>, CommandError> {
    tauri::async_runtime::spawn_blocking(|| {
        app_services::datasource_service::list_local_disks()
            .map(|disks| {
                disks
                    .into_iter()
                    .map(|disk| LocalDiskDto {
                        disk_number: disk.disk_number,
                        path: disk.path.display().to_string(),
                        size: disk.size,
                    })
                    .collect()
            })
            .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
