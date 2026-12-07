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
pub fn inspect_emulation_linux_bypass(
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
        "inspect-linux-bypass",
        move || {
            let (active, input) = decoded?;
            let connection = state
                .get_read_connection()
                .map_err(CommandError::from_service_error)?;
            state
                .emulation_registry
                .inspect_linux_bypass(
                    &crate::emulation_registry::BypassCaseRef {
                        case_conn: &connection,
                        case_root: &active.case_root,
                        case_id: &active.meta.id,
                    },
                    &input.session_id,
                    input.partition_index,
                )
                .map(codec::inspection)
                .map_err(CommandError::from_typed_service_error)
        },
        codec::inspection_response,
    )
}

#[tauri::command(async)]
pub fn install_emulation_efi_fallback(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::SessionRequest>(&request).and_then(|input| {
            Ok((
                support::session(&state, &input.case_id, &input.session_id)?,
                input,
            ))
        });
    let state = state.inner().clone();
    support::run(
        "efi-fallback",
        move || {
            let (_active, input) = decoded?;
            let result = state
                .emulation_registry
                .install_efi_fallback(&input.session_id)
                .map_err(CommandError::from_typed_service_error)?;
            write_emulation_edit_audit_log(
                &state,
                EmulationAuditEvent::EfiFallback,
                &input.session_id,
                &result.data_source_id,
                serde_json::json!({
                    "espPartitionIndex":result.esp_partition_index,
                    "strategy":result.strategy.map(|strategy| format!("{strategy:?}")),
                    "filesWritten":result.files_written, "alreadyPresent":result.already_present,
                }),
            );
            Ok(codec::efi(result))
        },
        codec::efi_response,
    )
}

#[tauri::command(async)]
pub fn repair_emulation_fs_journals(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::SessionRequest>(&request).and_then(|input| {
            Ok((
                support::session(&state, &input.case_id, &input.session_id)?,
                input,
            ))
        });
    let state = state.inner().clone();
    support::run(
        "filesystem-repair",
        move || {
            let (active, input) = decoded?;
            let connection = state
                .get_connection()
                .map_err(CommandError::from_service_error)?;
            let result = state
                .emulation_registry
                .repair_fs_journals(
                    &crate::emulation_registry::BypassCaseRef {
                        case_conn: &connection,
                        case_root: &active.case_root,
                        case_id: &active.meta.id,
                    },
                    &input.session_id,
                )
                .map_err(CommandError::from_typed_service_error)?;
            write_emulation_edit_audit_log(
                &state,
                EmulationAuditEvent::FsRepair,
                &input.session_id,
                &result.data_source_id,
                serde_json::json!({"items":result.items.iter().map(|item| serde_json::json!({
                "partitionIndex":item.partition_index, "initialState":format!("{:?}",item.initial_state),
                "state":format!("{:?}",item.state), "repaired":item.repaired, "logBytes":item.log_bytes,
            })).collect::<Vec<_>>()}),
            );
            Ok(codec::repair(result))
        },
        codec::repair_response,
    )
}
