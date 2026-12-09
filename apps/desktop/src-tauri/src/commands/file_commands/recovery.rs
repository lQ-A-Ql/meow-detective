use domain::DataSourceId;
use source_reconstruction::deleted_recovery;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{
    deleted_recovery as codec, proto::meow::recovery::deleted::v1 as wire, CommandError,
};

use crate::state::case_access::require_case;
use crate::{
    commands::command_support::{run_bound_case_read_command, run_bound_case_write_command},
    state::AppState,
};

mod export;
pub use export::export_deleted_recovery;

#[tauri::command(async)]
pub fn list_deleted_recoveries(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = crate::commands::protobuf::decode::<wire::ListDeletedRecoveriesRequest>(&request)
        .and_then(codec::list_request)
        .and_then(|input| Ok((require_case(&state, &input.case_id)?, input)));
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, input)) => {
                run_bound_case_read_command(state, active, move |connection, active| {
                    deleted_recovery::list_deleted_recoveries(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &DataSourceId(input.data_source_id),
                        input.partition_index,
                        input.offset,
                        input.limit,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::list_response(result))
    }
}

#[tauri::command(async)]
pub fn search_deleted_recoveries_by_hash(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::SearchDeletedRecoveriesByHashRequest>(&request)
            .and_then(codec::hash_request)
            .and_then(|(input, algorithm)| {
                Ok((require_case(&state, &input.case_id)?, input, algorithm))
            });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, input, algorithm)) => {
                run_bound_case_read_command(state, active, move |connection, active| {
                    deleted_recovery::search_deleted_recoveries_by_hash(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &DataSourceId(input.data_source_id),
                        algorithm,
                        &input.hash,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::hash_response(result))
    }
}

#[tauri::command(async)]
pub fn run_deleted_recovery(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = crate::commands::protobuf::decode::<wire::RunDeletedRecoveryRequest>(&request)
        .and_then(codec::run_request)
        .and_then(|input| Ok((require_case(&state, &input.case_id)?, input)));
    let state = state.inner().clone();
    let bitlocker = state.bitlocker_runtime().clone();
    async move {
        let result = match decoded {
            Ok((active, input)) => {
                run_bound_case_write_command(state, active, move |connection, active| {
                    deleted_recovery::DeletedRecoveryContext::new(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &DataSourceId(input.data_source_id),
                    )
                    .with_bitlocker_runtime(bitlocker)
                    .run(input.partition_index)
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::run_response(result))
    }
}

#[tauri::command(async)]
pub fn read_deleted_recovery_range(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::ReadDeletedRecoveryRangeRequest>(&request)
            .and_then(codec::range_request)
            .and_then(|input| Ok((require_case(&state, &input.case_id)?, input)));
    let state = state.inner().clone();
    let bitlocker = state.bitlocker_runtime().clone();
    async move {
        let result = match decoded {
            Ok((active, input)) => {
                run_bound_case_read_command(state, active, move |connection, active| {
                    deleted_recovery::DeletedRecoveryContext::new(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &DataSourceId(input.data_source_id),
                    )
                    .with_bitlocker_runtime(bitlocker)
                    .read_range(&input.recovery_id, input.offset, input.length)
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::range_response(result))
    }
}
