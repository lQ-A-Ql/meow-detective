use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::infrastructure::v1 as wire, CommandError};

use super::command_support::run_bound_case_read_command;
use crate::state::require_case;
use crate::state::AppState;

#[tauri::command(async)]
pub fn list_cluster_scopes(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::protobuf::decode::<wire::ListClusterScopesRequest>(&request)
        .and_then(|input| Ok((require_case(&state, &input.case_id)?, input)));
    let app_state = state.inner().clone();
    async move {
        let result = match input {
            Ok((active, input)) => {
                run_bound_case_read_command(app_state, active, move |connection, active| {
                    app_services::graph::list_cluster_scopes(
                        connection,
                        &active.meta.id,
                        input.before_sequence,
                        input.include_history,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::infrastructure_graph::snapshots_response(result))
    }
}

#[tauri::command(async)]
pub fn record_topology_judgment(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::protobuf::decode(&request)
        .and_then(transport::infrastructure_graph::judgment_request)
        .and_then(|(case, value)| Ok((require_case(&state, &case)?, value)));
    let app_state = state.inner().clone();
    async move {
        let result = match input {
            Ok((active, value)) => {
                super::command_support::run_bound_case_write_command(
                    app_state,
                    active,
                    move |connection, active| {
                        app_services::graph::record_topology_judgment(
                            connection,
                            &active.meta.id,
                            &value,
                        )
                        .map_err(CommandError::from_typed_service_error)
                    },
                )
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::infrastructure_graph::judgment_response(result))
    }
}

#[tauri::command(async)]
pub fn get_storage_range_plan(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input =
        super::protobuf::decode::<wire::GetStorageRangePlanRequest>(&request).and_then(|input| {
            let active = require_case(&state, &input.case_id)?;
            let range = transport::storage_range::request(input, &active.case_id)?;
            Ok((active, range))
        });
    let app_state = state.inner().clone();
    async move {
        let result = match input {
            Ok((active, range)) => {
                run_bound_case_read_command(app_state, active, move |connection, active| {
                    app_services::evidence::get_storage_range_plan(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &range,
                        &std::sync::atomic::AtomicBool::new(false),
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::storage_range::response(result))
    }
}

#[tauri::command(async)]
pub fn list_storage_objects(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::protobuf::decode::<wire::ListStorageObjectsRequest>(&request)
        .and_then(|input| Ok((require_case(&state, &input.case_id)?, input)));
    let app_state = state.inner().clone();
    async move {
        let result = match input {
            Ok((active, input)) => {
                run_bound_case_read_command(app_state, active, move |connection, active| {
                    app_services::graph::list_storage_objects(
                        connection,
                        &active.meta.id,
                        input.before_sequence,
                        input.include_history,
                        input.version_id.as_deref(),
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::infrastructure_graph::storage_response(result))
    }
}

#[tauri::command(async)]
pub fn get_infrastructure_graph(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::protobuf::decode::<wire::GetInfrastructureGraphRequest>(&request)
        .and_then(|request| require_case(&state, &request.case_id));
    let app_state = state.inner().clone();
    async move {
        let result = match input {
            Ok(active) => {
                run_bound_case_read_command(app_state, active, |connection, active| {
                    app_services::graph::get_infrastructure_graph(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::infrastructure_graph::response(result))
    }
}
