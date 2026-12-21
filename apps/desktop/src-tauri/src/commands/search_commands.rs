use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::{proto::meow::search::v1 as wire, CommandError};

use crate::commands::command_support::run_bound_case_read_command;
use crate::events::event_bridge;
use crate::state::require_case;
use crate::state::AppState;

/// Search files with explicit request parameters.
#[tauri::command(async)]
pub fn search_files_request(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request =
        super::protobuf::decode::<wire::CaseSearchFilesRequest>(&request).and_then(|input| {
            let query = input
                .search
                .ok_or_else(|| CommandError::invalid_input("search is required"))?;
            Ok((
                require_case(state.inner(), &input.case_id)?,
                transport::search::request(query)?,
            ))
        });
    let app_state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_case_read_command(app_state, active, move |connection, active| {
                    app_services::search::search_files_request_for_case(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &request,
                        |report| event_bridge::emit_performance_report_ready(&app, report),
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::search::response(result))
    }
}
