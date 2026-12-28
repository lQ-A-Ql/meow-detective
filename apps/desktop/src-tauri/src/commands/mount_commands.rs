use app_services::evidence::{
    record_image_unmount_audit, record_logical_mount_audit, MountService,
};
use domain::mount::MountStatus;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::mount::v1 as wire, CommandError};

use crate::state::require_active_case;
use crate::state::ActiveCaseSnapshot;
use crate::state::AppState;

mod physical;
pub use physical::mount_physical_image;

fn case(state: &AppState, case_id: &str) -> Result<ActiveCaseSnapshot, CommandError> {
    let active = require_active_case(state)?;
    if active.case_id != case_id || case_id.trim().is_empty() {
        return Err(CommandError::conflict("案件已经切换"));
    }
    Ok(active)
}

async fn run<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
    encode: fn(Result<T, CommandError>) -> Vec<u8>,
) -> Response {
    let result = tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|result| result);
    Response::new(encode(result))
}

#[tauri::command(async)]
pub fn mount_image(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode::<wire::MountImageRequest>(&request)
        .and_then(|input| Ok((case(&state, &input.case_id)?, input)));
    let state = state.inner().clone();
    run(
        move || {
            let (active, input) = decoded?;
            if input.data_source_id.trim().is_empty()
                || input
                    .mount_point
                    .as_ref()
                    .is_some_and(|value| value.trim().is_empty())
            {
                return Err(CommandError::invalid_input(
                    "mount source or point is invalid",
                ));
            }
            let session = state.with_case_read_session(&active, |connection| {
                MountService::new(connection, &active.case_root, &active.meta.id)
                    .logical(
                        &domain::DataSourceId(input.data_source_id),
                        input.partition_index as usize,
                        app_services::evidence::MountReadPolicy::default(),
                    )
                    .map_err(app_services::evidence::MountRegistryError::Session)
                    .map_err(CommandError::from_typed_service_error)
            })?;
            let registry = state.mount_registry();
            let status = registry
                .mount_session(session, input.mount_point.as_deref(), &active.case_id)
                .map_err(CommandError::from_typed_service_error)?;
            finish_mount(
                status,
                |status| {
                    state.with_case_write_session(&active, |connection| {
                        record_logical_mount_audit(connection, &active.meta.id, status)
                            .map_err(CommandError::from_typed_service_error)
                    })
                },
                |id| registry.unmount(id),
            )
        },
        transport::mount::response,
    )
}

/// Only publish success after audit. The audit callback must release its
/// database session before a failed write triggers host-side cleanup.
fn finish_mount<E: std::fmt::Display>(
    status: MountStatus,
    audit: impl FnOnce(&MountStatus) -> Result<(), CommandError>,
    unmount: impl FnOnce(&str) -> Result<(), E>,
) -> Result<MountStatus, CommandError> {
    if let Err(error) = audit(&status) {
        let mount_id = &status.target.mount_id;
        if let Err(cleanup_error) = unmount(mount_id) {
            tracing::error!(%cleanup_error, %mount_id, "Unaudited mount cleanup failed");
        }
        return Err(error);
    }
    Ok(status)
}

fn status(state: &AppState, case_id: &str, mount_id: &str) -> Result<MountStatus, CommandError> {
    if mount_id.trim().is_empty() {
        return Err(CommandError::invalid_input("mount id is required"));
    }
    if mount_id.starts_with("physical-") {
        state
            .physical_mount_registry()
            .require_case(case_id, mount_id)
            .and_then(|_| state.physical_mount_registry().status(mount_id))
            .map_err(CommandError::from_typed_service_error)
    } else {
        state
            .mount_registry()
            .require_case(case_id, mount_id)
            .and_then(|_| state.mount_registry().status(mount_id))
            .map_err(CommandError::from_typed_service_error)
    }
}

#[tauri::command(async)]
pub fn get_mount_status(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode::<wire::MountRequest>(&request)
        .and_then(|input| Ok((case(&state, &input.case_id)?, input.mount_id)));
    let state = state.inner().clone();
    run(
        move || {
            let (active, id) = decoded?;
            status(&state, &active.case_id, &id)
        },
        transport::mount::response,
    )
}

#[tauri::command(async)]
pub fn unmount_image(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode::<wire::MountRequest>(&request)
        .and_then(|input| Ok((case(&state, &input.case_id)?, input.mount_id)));
    let state = state.inner().clone();
    run(
        move || {
            let (active, id) = decoded?;
            let mounted = if id.starts_with("physical-") {
                state
                    .physical_mount_registry()
                    .status_for_release(&active.case_id, &id)
                    .map_err(CommandError::from_typed_service_error)?
            } else {
                status(&state, &active.case_id, &id)?
            };
            state.with_case_write_session(&active, |connection| {
                record_image_unmount_audit(connection, &active.meta.id, &mounted)
                    .map_err(CommandError::from_typed_service_error)
            })?;
            if id.starts_with("physical-") {
                state
                    .physical_mount_registry()
                    .unmount(&id)
                    .map_err(CommandError::from_typed_service_error)
            } else {
                state
                    .mount_registry()
                    .unmount(&id)
                    .map_err(CommandError::from_typed_service_error)
            }
        },
        transport::mount::unmount_response,
    )
}

#[tauri::command(async)]
pub fn list_mounts(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode::<wire::ListMountsRequest>(&request)
        .and_then(|input| case(&state, &input.case_id));
    let state = state.inner().clone();
    run(
        move || {
            let active = decoded?;
            let mut mounts = state
                .mount_registry()
                .list_for_case(&active.case_id)
                .map_err(CommandError::from_typed_service_error)?;
            mounts.extend(
                state
                    .physical_mount_registry()
                    .list_for_case(&active.case_id)
                    .map_err(CommandError::from_typed_service_error)?,
            );
            mounts.sort_by(|left, right| left.target.mount_id.cmp(&right.target.mount_id));
            Ok(mounts)
        },
        transport::mount::list_response,
    )
}

#[cfg(test)]
#[path = "../../tests/unit/commands/mount_commands.rs"]
mod tests;
