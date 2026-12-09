use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::infrastructure::v1 as wire, CommandError};

use super::command_support::run_bound_case_read_command;
use crate::state::case_access::require_case;
use crate::state::AppState;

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
                    app_services::infrastructure_graph_service::get_infrastructure_graph(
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

#[tauri::command(async)]
pub fn get_storage_range_plan(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input =
        super::protobuf::decode::<wire::GetStorageRangePlanRequest>(&request).and_then(|request| {
            let active = require_case(&state, &request.case_id)?;
            let request = transport::storage_range::request(request, &active.case_id)?;
            Ok((active, request))
        });
    let app_state = state.inner().clone();
    async move {
        let result = match input {
            Ok((active, request)) => {
                run_bound_case_read_command(app_state, active, move |connection, active| {
                    app_services::storage_range_service::get_storage_range_plan(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &request,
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
