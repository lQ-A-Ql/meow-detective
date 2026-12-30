use app_services::analysis as analysis_service;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::proto::meow::analysis::v1 as wire;
use transport::CommandError;

use super::support::{case_request, run_bound_read, set_request};
use crate::commands::command_support::run_bound_case_write_command;
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_linux_evidence_set_summary(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = set_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, import_set_id)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_linux_evidence_set_summary(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &import_set_id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::linux_set(result))
    }
}

#[tauri::command(async)]
pub fn list_linux_evidence_sets(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = case_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok(active) => {
                run_bound_read(state, active, |connection, active| {
                    analysis_service::list_linux_evidence_sets(connection, &active.meta.id)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::linux_sets(result))
    }
}

#[tauri::command(async)]
pub fn register_external_evidence_manifest(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input =
        crate::commands::protobuf::decode::<wire::RegisterExternalEvidenceRequest>(&request)
            .and_then(|input| {
                let active = crate::state::require_case(state.inner(), &input.case_id)?;
                Ok((active, input.manifest_json))
            });
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((active, manifest_json)) => {
                run_bound_case_write_command(state, active, move |connection, active| {
                    analysis_service::register_external_evidence_manifest(
                        connection,
                        &active.meta.id,
                        &manifest_json,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::external_evidence(result))
    }
}

#[tauri::command(async)]
pub fn list_external_evidence_sets(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = case_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok(active) => {
                run_bound_read(state, active, |connection, active| {
                    analysis_service::list_external_evidence_sets(connection, &active.meta.id)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::external_evidence_sets(result))
    }
}
