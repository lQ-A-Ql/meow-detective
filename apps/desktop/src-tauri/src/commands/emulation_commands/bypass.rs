use super::support;
use crate::{
    commands::command_support::{write_emulation_edit_audit_log, EmulationAuditEvent},
    state::AppState,
};
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{emulation as codec, proto::meow::emulation::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn apply_emulation_bypass(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::BypassRequest>(&request).and_then(|input| {
            let active = support::session(&state, &input.case_id, &input.session_id)?;
            let action = codec::action(input.action)?;
            Ok((active, input, action))
        });
    let state = state.inner().clone();
    support::run(
        "windows-bypass",
        move || {
            let (active, input, action) = decoded?;
            let connection = state
                .get_connection()
                .map_err(CommandError::from_service_error)?;
            let result = state
                .emulation_registry
                .apply_bypass(
                    &crate::emulation_registry::BypassCaseRef {
                        case_conn: &connection,
                        case_root: &active.case_root,
                        case_id: &active.meta.id,
                    },
                    &input.session_id,
                    input.partition_index,
                    input.rid,
                    action,
                )
                .map_err(CommandError::from_typed_service_error)?;
            write_emulation_edit_audit_log(
                &state,
                EmulationAuditEvent::Bypass,
                &input.session_id,
                &result.data_source_id,
                serde_json::json!({
                    "partitionIndex":result.partition_index, "rid":result.rid, "username":result.username,
                    "action":format!("{action:?}"), "passwordCleared":result.password_cleared,
                    "accountEnabled":result.account_enabled, "alreadyPasswordless":result.already_passwordless,
                }),
            );
            Ok(codec::bypass(result))
        },
        codec::bypass_response,
    )
}

#[tauri::command(async)]
pub fn cleanup_emulation_osdata(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = crate::commands::protobuf::decode::<wire::SessionPartitionRequest>(&request)
        .and_then(|input| {
            Ok((
                support::session(&state, &input.case_id, &input.session_id)?,
                input,
            ))
        });
    let state = state.inner().clone();
    support::run(
        "cleanup-osdata",
        move || {
            let (active, input) = decoded?;
            let connection = state
                .get_connection()
                .map_err(CommandError::from_service_error)?;
            let result = state
                .emulation_registry
                .cleanup_osdata(
                    &crate::emulation_registry::BypassCaseRef {
                        case_conn: &connection,
                        case_root: &active.case_root,
                        case_id: &active.meta.id,
                    },
                    &input.session_id,
                    input.partition_index,
                )
                .map_err(CommandError::from_typed_service_error)?;
            write_emulation_edit_audit_log(
                &state,
                EmulationAuditEvent::OsdataCleanup,
                &input.session_id,
                &result.data_source_id,
                serde_json::json!({
                    "partitionIndex":result.partition_index, "state":format!("{:?}",result.state),
                    "editsApplied":result.edits_applied,
                }),
            );
            Ok(codec::osdata(result))
        },
        codec::osdata_response,
    )
}

#[tauri::command(async)]
pub fn apply_emulation_linux_bypass(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::LinuxBypassRequest>(&request).and_then(|input| {
            if input.username.trim().is_empty() {
                return Err(CommandError::invalid_input("username is required"));
            }
            Ok((
                support::session(&state, &input.case_id, &input.session_id)?,
                input,
            ))
        });
    let state = state.inner().clone();
    support::run(
        "linux-bypass",
        move || {
            let (active, input) = decoded?;
            let connection = state
                .get_connection()
                .map_err(CommandError::from_service_error)?;
            let result = state
                .emulation_registry
                .apply_linux_bypass(
                    &crate::emulation_registry::BypassCaseRef {
                        case_conn: &connection,
                        case_root: &active.case_root,
                        case_id: &active.meta.id,
                    },
                    &input.session_id,
                    input.partition_index,
                    &input.username,
                )
                .map_err(CommandError::from_typed_service_error)?;
            write_emulation_edit_audit_log(
                &state,
                EmulationAuditEvent::LinuxBypass,
                &input.session_id,
                &result.data_source_id,
                serde_json::json!({
                    "partitionIndex":result.partition_index, "username":result.username,
                    "passwordSet":result.password_set, "alreadyConfigured":result.already_configured,
                    "status":format!("{:?}",result.status), "method":format!("{:?}",result.method),
                    "reason":result.reason.map(|reason| format!("{reason:?}")),
                }),
            );
            Ok(codec::linux_bypass(result))
        },
        codec::linux_bypass_response,
    )
}
