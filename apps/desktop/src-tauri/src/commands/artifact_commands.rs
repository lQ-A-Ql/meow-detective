use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::artifacts::v1 as wire, CommandError};

use super::{command_support::run_bound_case_read_command, protobuf::decode_body};
use crate::state::case_access::require_case;
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_artifact_families(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = decode_body::<wire::GetArtifactFamiliesRequest>(request.body())
        .and_then(|request| require_case(state.inner(), &request.case_id));
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(active) => {
                run_bound_case_read_command(state, active, |connection, active| {
                    app_services::artifact_service::get_artifact_families_for_case(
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
        Response::new(transport::artifacts::families_response(result))
    }
}

#[tauri::command(async)]
pub fn get_artifact_rows_request(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = decode_body::<wire::GetArtifactRowsRequest>(request.body()).and_then(|request| {
        let active = require_case(state.inner(), &request.case_id)?;
        Ok((active, transport::artifacts::rows_request(request)?))
    });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, request)) => {
                run_bound_case_read_command(state, active, move |connection, active| {
                    app_services::artifact_service::get_artifact_rows_page_with_cursor_for_case(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        request.family.as_deref(),
                        request.offset,
                        request.limit,
                        request.cursor.as_deref(),
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::artifacts::rows_response(result))
    }
}

#[tauri::command(async)]
pub fn get_artifact_family_counts(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = decode_body::<wire::GetArtifactFamilyCountsRequest>(request.body())
        .and_then(|request| require_case(state.inner(), &request.case_id));
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(active) => {
                run_bound_case_read_command(state, active, |connection, active| {
                    app_services::artifact_service::get_artifact_family_counts_for_case(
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
        Response::new(transport::artifacts::counts_response(result))
    }
}

#[tauri::command(async)]
pub fn get_artifact_by_id(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = decode_body::<wire::GetArtifactByIdRequest>(request.body())
        .and_then(transport::artifacts::artifact_request)
        .and_then(|reference| Ok((require_case(state.inner(), reference.case_id())?, reference)));
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, artifact_ref)) => {
                run_bound_case_read_command(state, active, move |connection, active| {
                    app_services::artifact_service::get_artifact_row_by_id_for_case(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &artifact_ref,
                    )
                    .map_err(CommandError::from_typed_service_error)?
                    .ok_or_else(|| CommandError::not_found("Artifact"))
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::artifacts::row_response(result))
    }
}
