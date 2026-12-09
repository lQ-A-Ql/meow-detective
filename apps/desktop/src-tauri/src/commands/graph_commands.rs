use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::graph::v1 as wire, CommandError};

use super::command_support::run_bound_case_read_command;
use crate::state::case_access::require_case;
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_graph_snapshot(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = super::protobuf::decode::<wire::GetGraphSnapshotRequest>(&request)
        .and_then(|request| require_case(&state, &request.case_id));
    let app_state = state.inner().clone();
    async move {
        let result = match request {
            Ok(active) => {
                run_bound_case_read_command(app_state, active, |conn, snapshot| {
                    app_services::graph_service::get_graph_snapshot_for_case_read_only(
                        conn,
                        &snapshot.case_root,
                        &snapshot.case_id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::graph::snapshot_response(result))
    }
}

#[tauri::command(async)]
pub fn query_graph(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request =
        super::protobuf::decode::<wire::QueryGraphRequest>(&request).and_then(|request| {
            let active = require_case(&state, &request.case_id)?;
            let query = request
                .query
                .ok_or_else(|| CommandError::invalid_input("query is required"))?;
            Ok((active, transport::graph::query(query)))
        });
    let app_state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, query)) => {
                run_bound_case_read_command(app_state, active, move |conn, snapshot| {
                    app_services::graph_service::query_graph_for_case_read_only(
                        conn,
                        &snapshot.case_root,
                        &snapshot.case_id,
                        query,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::graph::query_response(result))
    }
}

#[tauri::command(async)]
pub fn list_graph_nodes(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request =
        super::protobuf::decode::<wire::ListGraphNodesRequest>(&request).and_then(|request| {
            let active = require_case(&state, &request.case_id)?;
            if request.limit == 0 {
                return Err(CommandError::invalid_input("limit is required"));
            }
            Ok((
                active,
                domain::graph_query::ListGraphNodesRequest {
                    limit: request.limit,
                    offset: request.offset,
                },
            ))
        });
    let app_state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_case_read_command(app_state, active, move |conn, snapshot| {
                    app_services::graph_service::list_graph_nodes_for_case(
                        conn,
                        &snapshot.case_root,
                        &snapshot.case_id,
                        request,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::graph::nodes_response(result))
    }
}

#[tauri::command(async)]
pub fn get_node_neighborhood(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request =
        super::protobuf::decode::<wire::GetNodeNeighborhoodRequest>(&request).and_then(|request| {
            let active = require_case(&state, &request.case_id)?;
            if request.node_id.trim().is_empty() {
                return Err(CommandError::invalid_input("nodeId is required"));
            }
            Ok((active, request))
        });
    let app_state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_case_read_command(app_state, active, move |conn, snapshot| {
                    app_services::graph_service::get_node_neighborhood_for_case_read_only(
                        conn,
                        &snapshot.case_root,
                        &snapshot.case_id,
                        &request.node_id,
                        request.depth,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::graph::neighborhood_response(result))
    }
}

#[tauri::command(async)]
pub fn get_provenance_chain(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request =
        super::protobuf::decode::<wire::GetProvenanceChainRequest>(&request).and_then(|request| {
            let active = require_case(&state, &request.case_id)?;
            if request.edge_id.trim().is_empty() {
                return Err(CommandError::invalid_input("edgeId is required"));
            }
            Ok((active, request))
        });
    let app_state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_case_read_command(app_state, active, move |conn, snapshot| {
                    app_services::graph_service::get_provenance_chain_for_case_read_only(
                        conn,
                        &snapshot.case_root,
                        &snapshot.case_id,
                        &request.edge_id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::graph::provenance_response(result))
    }
}
