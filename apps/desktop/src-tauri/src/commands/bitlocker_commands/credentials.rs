use crate::commands::command_support::run_active_case_command;
use crate::state::AppState;
use tauri::ipc::Request;
use transport::{proto::meow::bitlocker::v1 as wire, CommandError};

pub(super) struct UnlockRequest {
    target: domain::bitlocker::BitLockerVolumeTarget,
    credential: app_services::bitlocker_service::Passphrase,
}

pub(super) fn request(request: &Request<'_>) -> Result<UnlockRequest, CommandError> {
    let input = crate::commands::protobuf::decode::<wire::CredentialRequest>(request)?;
    let credential = app_services::bitlocker_service::Passphrase::new(input.credential);
    let revision = transport::bitlocker::source_revision(input.source_revision)?;
    if credential.is_empty() {
        return Err(CommandError::invalid_input(
            "A BitLocker credential is required",
        ));
    }
    Ok(UnlockRequest {
        target: domain::bitlocker::BitLockerVolumeTarget {
            source_revision: revision,
            partition_index: input.partition_index,
        },
        credential,
    })
}

pub(super) async fn execute(
    state: AppState,
    input: UnlockRequest,
    recovery: bool,
) -> Result<domain::bitlocker::BitLockerVolumeStatus, CommandError> {
    let preview = state.preview_runtime().clone();
    let runtime = state.bitlocker_runtime().clone();
    let keys = state.bitlocker_key_store().clone();
    run_active_case_command(state, move |connection, active| {
        let context = app_services::bitlocker_service::BitLockerRuntimeContext::new(
            &preview,
            &runtime,
            keys.as_ref(),
        );
        let source = super::support::resolve(connection, active, &input.target)?;
        let unlock = if recovery {
            app_services::bitlocker_service::unlock_bitlocker_with_recovery_password
        } else {
            app_services::bitlocker_service::unlock_bitlocker_with_password
        };
        unlock(connection, &source, input.credential, context)
            .map_err(CommandError::from_typed_service_error)
    })
    .await
}
