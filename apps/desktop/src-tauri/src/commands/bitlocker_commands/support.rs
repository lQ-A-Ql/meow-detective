use tauri::ipc::Request;
use transport::{proto::meow::bitlocker::v1 as wire, CommandError};

use crate::commands::command_support::{
    run_active_case_command, run_case_read_command as run_read_case_command,
};
use crate::state::AppState;

pub(super) fn volume_request(
    request: &Request<'_>,
) -> Result<domain::bitlocker::BitLockerVolumeTarget, CommandError> {
    crate::commands::protobuf::decode::<wire::VolumeRequest>(request)
        .and_then(transport::bitlocker::target)
}

pub(super) fn resolve(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    active: &crate::state::case_access::ActiveCaseSnapshot,
    request: &domain::bitlocker::BitLockerVolumeTarget,
) -> Result<app_services::bitlocker_service::BitLockerSource, CommandError> {
    if request.source_revision.case_id != active.case_id {
        return Err(CommandError::invalid_input(
            "sourceRevision belongs to a different case",
        ));
    }
    app_services::bitlocker_service::resolve_bitlocker_volume(
        connection,
        &active.case_root,
        &request.source_revision,
        request.partition_index,
    )
    .map_err(CommandError::from_typed_service_error)
}

pub(super) async fn execute(
    state: AppState,
    request: Result<domain::bitlocker::BitLockerVolumeTarget, CommandError>,
    writable: bool,
    operation: app_services::bitlocker_service::VolumeOperation,
) -> Result<domain::bitlocker::BitLockerVolumeStatus, CommandError> {
    let request = request?;
    let preview = state.preview_runtime().clone();
    let runtime = state.bitlocker_runtime().clone();
    let keys = state.bitlocker_key_store().clone();
    if writable {
        run_active_case_command(state, move |connection, active| {
            execute_write_operation(
                &preview,
                &runtime,
                keys.as_ref(),
                operation,
                connection,
                active,
                &request,
            )
        })
        .await
    } else {
        run_read_case_command(state, move |connection, active| {
            execute_read_operation(
                &preview,
                &runtime,
                keys.as_ref(),
                operation,
                connection,
                active,
                &request,
            )
        })
        .await
    }
}

fn execute_write_operation(
    preview: &std::sync::Arc<app_services::evidence::PreviewRuntimeRegistry>,
    runtime: &std::sync::Arc<evidence_access::bitlocker_runtime::BitLockerUnlockRegistry>,
    keys: &dyn app_services::bitlocker_service::BitLockerKeyStore,
    operation: app_services::bitlocker_service::VolumeOperation,
    connection: &mut persistence_sqlite::CaseWriteSession,
    active: &crate::state::case_access::ActiveCaseSnapshot,
    request: &domain::bitlocker::BitLockerVolumeTarget,
) -> Result<domain::bitlocker::BitLockerVolumeStatus, CommandError> {
    let context =
        app_services::bitlocker_service::BitLockerRuntimeContext::new(preview, runtime, keys);
    let source = resolve(connection, active, request)?;
    app_services::bitlocker_service::execute_volume_write_operation(
        operation, connection, &source, context,
    )
    .map_err(CommandError::from_typed_service_error)
}

fn execute_read_operation(
    preview: &std::sync::Arc<app_services::evidence::PreviewRuntimeRegistry>,
    runtime: &std::sync::Arc<evidence_access::bitlocker_runtime::BitLockerUnlockRegistry>,
    keys: &dyn app_services::bitlocker_service::BitLockerKeyStore,
    operation: app_services::bitlocker_service::VolumeOperation,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    active: &crate::state::case_access::ActiveCaseSnapshot,
    request: &domain::bitlocker::BitLockerVolumeTarget,
) -> Result<domain::bitlocker::BitLockerVolumeStatus, CommandError> {
    let context =
        app_services::bitlocker_service::BitLockerRuntimeContext::new(preview, runtime, keys);
    let source = resolve(connection, active, request)?;
    app_services::bitlocker_service::execute_volume_read_operation(
        operation, connection, &source, context,
    )
    .map_err(CommandError::from_typed_service_error)
}
