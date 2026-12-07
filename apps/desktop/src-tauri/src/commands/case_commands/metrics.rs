use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::{proto::meow::nested::v1 as wire, CommandError};

use crate::state::AppState;

mod sources;
pub use sources::{get_case_metrics, get_data_sources, get_recent_objects, rename_data_source};

#[tauri::command(async)]
pub fn get_nested_evidence_lineage(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<wire::GetNestedLineageRequest>(&request)
        .and_then(transport::evidence_tasks::lineage_source)
        .and_then(|source| {
            Ok((
                crate::commands::command_support::require_case(state.inner(), &source.case_id)?,
                source,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((expected, source)) => {
                crate::commands::command_support::run_bound_case_read_command(
                    state,
                    expected,
                    move |connection, active| {
                        app_services::nested_evidence_service::list_for_parent(
                            connection,
                            &active.case_root,
                            &active.meta.id,
                            &source,
                        )
                        .map_err(CommandError::from_typed_service_error)
                    },
                )
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::evidence_tasks::lineage_response(result))
    }
}

#[tauri::command(async)]
pub fn materialize_nested_evidence(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<wire::MaterializeNestedRequest>(&request)
        .and_then(transport::evidence_tasks::materialize_request)
        .and_then(|(case, request)| {
            Ok((
                crate::commands::command_support::require_case(state.inner(), &case)?,
                request,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((expected, request)) => tauri::async_runtime::spawn_blocking(move || {
                crate::evidence_task_jobs::start(
                    state,
                    app,
                    expected,
                    domain::evidence_task::EvidenceTaskRequest::NestedImport(request),
                )
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|result| result),
            Err(error) => Err(error),
        };
        Response::new(transport::evidence_tasks::response(result))
    }
}
