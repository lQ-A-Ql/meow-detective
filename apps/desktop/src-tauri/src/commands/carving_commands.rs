use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::carving::actions::v1 as wire, CommandError};

use super::command_support::{run_bound_case_read_command, run_bound_case_write_command};
use crate::state::case_access::require_case;

#[tauri::command(async)]
pub fn read_carved_artifact_range(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::protobuf::decode::<wire::ReadCarvedArtifactRangeRequest>(&request).and_then(
        |request| {
            let active = require_case(state.inner(), &request.case_id)?;
            let request = transport::carving_actions::range_request(request, &active.case_id)?;
            Ok((active, request))
        },
    );
    let app_state = state.inner().clone();
    async move {
        let result = match input {
            Ok((active, request)) => {
                run_bound_case_read_command(app_state, active, move |conn, active| {
                    app_services::carving_service::read_carved_artifact_range(
                        conn,
                        &active.case_root,
                        &active.meta.id,
                        &request,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::carving_actions::range_response(result))
    }
}

#[tauri::command(async)]
pub fn export_carved_artifact(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::protobuf::decode::<wire::ExportCarvedArtifactRequest>(&request).and_then(
        |request| {
            let active = require_case(state.inner(), &request.case_id)?;
            let request = transport::carving_actions::export_request(request, &active.case_id)?;
            Ok((active, request))
        },
    );
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((active, request)) => {
                run_bound_case_write_command(state, active, move |conn, active| {
                    app_services::carving_service::export_carved_artifact(
                        conn,
                        &active.case_root,
                        &active.meta.id,
                        &request,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::carving_actions::export_response(result))
    }
}

#[tauri::command(async)]
pub fn search_carved_artifacts(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::protobuf::decode::<wire::SearchCarvedArtifactsRequest>(&request).and_then(
        |request| {
            let active = require_case(state.inner(), &request.case_id)?;
            let request = transport::carving_actions::search_request(request, &active.case_id)?;
            Ok((active, request))
        },
    );
    let app_state = state.inner().clone();
    async move {
        let result = match input {
            Ok((active, request)) => {
                run_bound_case_read_command(app_state, active, move |conn, active| {
                    app_services::carving_service::search_carved_artifacts(
                        conn,
                        &active.case_root,
                        &active.meta.id,
                        &request,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::carving_actions::search_response(result))
    }
}
