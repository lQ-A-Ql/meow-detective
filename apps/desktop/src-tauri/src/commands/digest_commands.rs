use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::CommandError;

use super::command_support::run_bound_case_read_command;
use crate::state::case_access::require_case;
use crate::state::AppState;

#[tauri::command(async)]
pub fn list_evidence_digests(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = crate::commands::protobuf::decode::<
        transport::proto::meow::digest::v1::ListDigestResultsRequest,
    >(&request)
    .and_then(|request| {
        let active = require_case(state.inner(), &request.case_id)?;
        let request = transport::digest_results::request(request, &active.case_id)?;
        Ok((active, request))
    });
    let app_state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_case_read_command(app_state, active, move |conn, active| {
                    evidence_access::digest_service::results::list(
                        conn,
                        &active.case_root,
                        &active.meta.id,
                        request,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::digest_results::response(result))
    }
}

/// Every command calculation enters the shared persistent task lifecycle.
#[tauri::command(async)]
pub fn calculate_evidence_digest(
    state: State<'_, AppState>,
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
) -> impl std::future::Future<Output = tauri::ipc::Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<
        transport::proto::meow::tasks::request::v1::StartEvidenceTaskRequest,
    >(&request)
    .and_then(transport::evidence_tasks::start_request)
    .and_then(|(case, request)| {
        if !matches!(
            &request,
            domain::evidence_task::EvidenceTaskRequest::Digest(_)
        ) {
            return Err(CommandError::invalid_input(
                "Digest command requires a digest task",
            ));
        }
        Ok((
            crate::state::case_access::require_case(state.inner(), &case)?,
            request,
        ))
    });
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((expected, request)) => tauri::async_runtime::spawn_blocking(move || {
                crate::evidence_task_jobs::start(state, app, expected, request)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|result| result),
            Err(error) => Err(error),
        };
        tauri::ipc::Response::new(transport::evidence_tasks::response(result))
    }
}
