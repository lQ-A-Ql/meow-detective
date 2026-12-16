use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::{proto::meow::search::v1 as wire, CommandError};

use crate::commands::command_support::get_case_read_connection;
use crate::events::event_bridge;
use crate::state::case_access::snapshot_active_case;
use crate::state::AppState;

/// Search files with explicit request parameters.
#[tauri::command(async)]
pub fn search_files_request(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = super::protobuf::decode::<wire::SearchFilesRequest>(&request)
        .and_then(transport::search::request);
    let app_state = state.inner().clone();
    async move {
        let result = tauri::async_runtime::spawn_blocking(move || {
            let request = request?;
            let Some(active) = snapshot_active_case(&app_state)? else {
                return Ok(empty_search_result_page());
            };
            let connection = get_case_read_connection(&app_state)?;
            let page = app_services::search_service::search_files_request_for_case(
                connection.session(),
                &active.case_root,
                &active.meta.id,
                &request,
                |report| event_bridge::emit_performance_report_ready(&app, report),
            )
            .map_err(CommandError::from_typed_service_error)?;
            drop(connection);
            app_services::search_service::record_search_step(
                &active.case_root,
                &active.meta.id,
                &request,
                page.total,
                page.took_ms as u32,
            );
            Ok(page)
        })
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|result| result);
        Response::new(transport::search::response(result))
    }
}

fn empty_search_result_page() -> domain::file_search::SearchFileResultPage {
    domain::file_search::SearchFileResultPage {
        total: 0,
        available: 0,
        truncated: false,
        took_ms: 0,
        items: vec![],
        coverage: Default::default(),
        next_cursor: None,
    }
}
