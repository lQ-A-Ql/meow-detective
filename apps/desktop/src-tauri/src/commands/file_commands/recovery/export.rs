use std::path::Path;

use domain::{deleted_recovery::DeletedRecoveryExport, DataSourceId};
use source_reconstruction::deleted_recovery::DeletedRecoveryContext;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{
    deleted_recovery as codec, proto::meow::recovery::deleted::v1 as wire, CommandError,
};

use crate::state::case_access::require_case;
use crate::{
    commands::{
        command_support::run_bound_case_write_command,
        file_commands::support::persist_file_extract_audit,
    },
    state::AppState,
};

#[tauri::command(async)]
pub fn export_deleted_recovery(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = crate::commands::protobuf::decode::<wire::ExportDeletedRecoveryRequest>(&request)
        .and_then(codec::export_request)
        .and_then(|input| Ok((require_case(&state, &input.case_id)?, input)));
    let state = state.inner().clone();
    let bitlocker = state.bitlocker_runtime().clone();
    async move {
        let result = match decoded {
            Ok((active, input)) => {
                run_bound_case_write_command(state, active, move |connection, active| {
                    let outcome = DeletedRecoveryContext::new(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &DataSourceId(input.data_source_id),
                    )
                    .with_bitlocker_runtime(bitlocker)
                    .export(
                        &input.recovery_id,
                        Path::new(&input.destination_path),
                        input.overwrite,
                    )
                    .map_err(CommandError::from_typed_service_error);
                    let details = audit_details(&input.destination_path, input.overwrite, &outcome);
                    if let Err(error) = persist_file_extract_audit(
                        connection,
                        Some(&active.case_id),
                        &input.recovery_id,
                        details,
                    ) {
                        tracing::error!(
                            recovery_id = %input.recovery_id,
                            error_code = %error.code,
                            "Failed to persist deleted recovery export audit"
                        );
                    }
                    outcome
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::export_response(result))
    }
}

fn audit_details(
    destination: &str,
    overwrite: bool,
    outcome: &Result<DeletedRecoveryExport, CommandError>,
) -> serde_json::Value {
    let destination_file_name = Path::new(destination)
        .file_name()
        .and_then(|name| name.to_str());
    match outcome {
        Ok(export) => serde_json::json!({
            "operation": "deletedRecoveryExport",
            "status": "ok",
            "overwrite": overwrite,
            "destinationFileName": destination_file_name,
            "bytesWritten": export.bytes_written,
            "sha256": export.sha256,
        }),
        Err(error) => serde_json::json!({
            "operation": "deletedRecoveryExport",
            "status": "failed",
            "overwrite": overwrite,
            "destinationFileName": destination_file_name,
            "errorCode": error.code,
            "errorCategory": error.category,
        }),
    }
}
