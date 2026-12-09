use crate::state::case_access::require_case;
use crate::{commands::command_support::run_bound_case_read_command, state::AppState};
use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::{
    proto::meow::{content::index::v1 as index, tasks::request::v1 as wire},
    CommandError,
};

#[tauri::command(async)]
pub fn get_content_index_coverage(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<index::ContentIndexCoverageRequest>(&request)
        .and_then(transport::evidence_tasks::coverage_request)
        .and_then(|source| {
            let expected = require_case(state.inner(), &source.case_id)?;
            Ok((source, expected))
        });
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((source, expected)) => {
                run_bound_case_read_command(state, expected, move |connection, active| {
                    app_services::content_index_service::coverage::get(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &source,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::evidence_tasks::coverage_response(result))
    }
}

#[tauri::command(async)]
pub fn start_evidence_task(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<wire::StartEvidenceTaskRequest>(&request)
        .and_then(transport::evidence_tasks::start_request)
        .and_then(|(case_id, request)| Ok((require_case(state.inner(), &case_id)?, request)));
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
        Response::new(transport::evidence_tasks::response(result))
    }
}

#[tauri::command(async)]
pub fn get_evidence_task(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<wire::EvidenceTaskRequestById>(&request)
        .and_then(transport::evidence_tasks::task_request)
        .and_then(|(case_id, task)| Ok((require_case(state.inner(), &case_id)?, task)));
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((expected, task)) => {
                run_bound_case_read_command(state, expected, move |connection, active| {
                    app_services::evidence_tasks::get(connection, &active.meta.id, &task)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::evidence_tasks::response(result))
    }
}

#[tauri::command(async)]
pub fn cancel_evidence_task(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<wire::EvidenceTaskRequestById>(&request)
        .and_then(transport::evidence_tasks::task_request)
        .and_then(|(case_id, task)| Ok((require_case(state.inner(), &case_id)?, task)));
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((expected, task)) => tauri::async_runtime::spawn_blocking(move || {
                crate::evidence_task_jobs::cancel(&state, expected, &task)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|result| result),
            Err(error) => Err(error),
        };
        Response::new(transport::evidence_tasks::response(result))
    }
}
