use app_services::evidence as storage_recovery_service;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::storage::recovery::v1 as wire, CommandError};

use crate::commands::command_support::run_bound_case_write_command;
use crate::state::require_case;
use crate::state::AppState;

mod codec;

#[tauri::command(async)]
pub fn get_storage_recovery_report(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode::<wire::GetStorageRecoveryReportRequest>(&request)
        .and_then(|input| require_case(&state, &input.case_id));
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(active) => {
                run_bound_case_write_command(state, active, |connection, active| {
                    storage_recovery_service::scan_case(
                        connection,
                        &active.case_root,
                        &active.case_id,
                    )
                    .map_err(|error| CommandError::internal(error.to_string()))
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::report_response(result))
    }
}

#[tauri::command(async)]
pub fn repair_storage_operation(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode::<wire::RepairStorageOperationRequest>(&request)
        .and_then(codec::repair_request)
        .and_then(|input| Ok((require_case(&state, &input.case_id)?, input)));
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, input)) => {
                run_bound_case_write_command(state, active, move |connection, active| {
                    storage_recovery_service::repair_operation(
                        connection,
                        &active.case_id,
                        &input.operation_id,
                        &input.reason,
                    )
                    .map_err(|error| CommandError::internal(error.to_string()))
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::repair_response(result))
    }
}
