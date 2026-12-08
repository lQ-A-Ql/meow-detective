use tauri::ipc::{Request, Response};
use transport::{proto::meow::imports::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn list_local_disks(
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<wire::ListLocalDisksRequest>(&request);
    async move {
        let result = tauri::async_runtime::spawn_blocking(move || {
            input?;
            evidence_access::datasource_service::list_local_disks()
                .map(|disks| {
                    disks
                        .into_iter()
                        .map(|disk| (disk.disk_number, disk.path.display().to_string(), disk.size))
                        .collect()
                })
                .map_err(CommandError::from_typed_service_error)
        })
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|value| value);
        Response::new(transport::imports::local_disks_response(result))
    }
}
