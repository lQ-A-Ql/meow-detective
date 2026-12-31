use app_services::analysis;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::analysis::v1::RegisterExternalEvidenceRequest, CommandError};

use super::support::{case_request, run_bound_read};
use crate::commands::{command_support::run_bound_case_write_command, protobuf::decode};
use crate::state::{require_case, AppState};

#[tauri::command(async)]
pub fn register_external_evidence_manifest(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = decode::<RegisterExternalEvidenceRequest>(&request)
        .and_then(|input| Ok((require_case(&state, &input.case_id)?, input.manifest_json)));
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((active, manifest)) => {
                run_bound_case_write_command(state, active, move |connection, active| {
                    analysis::register_external_evidence_manifest(
                        connection,
                        &active.meta.id,
                        &manifest,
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
                    analysis::list_external_evidence_sets(connection, &active.meta.id)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::external_evidence_sets(result))
    }
}
