use crate::state::AppState;
use app_services::evidence::{record_physical_mount_audit, MountService};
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
            let registry = state.physical_mount_registry();
            let source_id = domain::DataSourceId(input.data_source_id);
            registry
                .reject_duplicate(&active.meta.id, &source_id)
                .map_err(CommandError::from_typed_service_error)?;
            let prepared = state.with_case_read_session(&active, |connection| {
                MountService::new(connection, &active.case_root, &active.meta.id)
                    .physical(&source_id)
                    .map_err(crate::physical_mount_registry::PhysicalMountRegistryError::Source)
                    .map_err(CommandError::from_typed_service_error)
            })?;
            let status = registry
                .mount_prepared(prepared)
                .map_err(CommandError::from_typed_service_error)?;
            super::finish_mount(
                status,
                |status| {
                    let binding = registry
                        .binding(&status.target.mount_id)
                        .map_err(CommandError::from_typed_service_error)?;
                    state.with_case_write_session(&active, |connection| {
                        record_physical_mount_audit(connection, &active.meta.id, status, &binding)
                            .map_err(CommandError::from_typed_service_error)
                    })
                },
                |id| registry.unmount(id),
            )
        },
        transport::mount::response,
    )
}
