use crate::state::AppState;
use source_reconstruction::mount_service::record_physical_mount_audit;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::mount::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn mount_physical_image(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = crate::commands::protobuf::decode::<wire::MountPhysicalImageRequest>(&request)
        .and_then(|input| Ok((super::case(&state, &input.case_id)?, input)));
    let state = state.inner().clone();
    super::run(
        move || {
            let (active, input) = decoded?;
            if input.data_source_id.trim().is_empty() {
                return Err(CommandError::invalid_input("mount source is required"));
            }
            let mut read_connection = state.get_read_connection()?;
            let mut connection = state.get_connection()?;
            let registry = state.physical_mount_registry();
            let status = registry
                .mount(
                    read_connection.session_mut(),
                    &active.case_root,
                    &active.meta.id,
                    &domain::DataSourceId(input.data_source_id),
                )
                .map_err(CommandError::from_typed_service_error)?;
            drop(read_connection);
            let audit = registry
                .binding(&status.target.mount_id)
                .map_err(CommandError::from_typed_service_error)
                .and_then(|binding| {
                    record_physical_mount_audit(
                        connection.session_mut(),
                        &active.meta.id,
                        &status,
                        &binding,
                    )
                    .map_err(CommandError::from_typed_service_error)
                });
            if let Err(error) = audit {
                if let Err(cleanup_error) = registry.unmount(&status.target.mount_id) {
                    tracing::error!(%cleanup_error, mount_id = %status.target.mount_id, "Unaudited mount cleanup failed");
                }
                return Err(error);
            }
            Ok(status)
        },
        transport::mount::response,
    )
}
