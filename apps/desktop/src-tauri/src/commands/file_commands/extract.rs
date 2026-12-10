use app_services::evidence::{
    CaseFileExtractionRequest, EvidenceService, FileExtractionDestinationScope,
    FileExtractionProgressUpdate,
};
use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::{proto::meow::evidence::v1 as wire, CommandError};

use crate::state::AppState;

use super::extract_progress::{emit_copy_update, emit_preparing, emit_terminal};

/// Extract a file from evidence to a user-selected destination path.
#[tauri::command(async)]
pub fn extract_file(
    app: AppHandle,
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = crate::commands::protobuf::decode::<wire::ExtractFileRequest>(&request)
        .and_then(transport::catalog::extraction_request);
    let app_state = state.inner().clone();
    async move {
        let result = match request {
            Ok(request) => tauri::async_runtime::spawn_blocking(move || {
                run_extraction(app, app_state, request)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|value| value),
            Err(error) => Err(error),
        };
        Response::new(transport::catalog::extraction_response(result))
    }
}

fn run_extraction(
    app: AppHandle,
    app_state: AppState,
    request: domain::file_catalog::FileExtractionRequest,
) -> Result<domain::file_catalog::FileExtractionResult, CommandError> {
    let source = request
        .file_ref
        .source()
        .ok_or_else(|| CommandError::invalid_input("file source is missing"))?;
    let local = request
        .file_ref
        .local_id()
        .ok_or_else(|| CommandError::invalid_input("file entry is missing"))?;
    let file_id = persistence_source::control::GlobalFileId::new(
        domain::DataSourceId(source.source_id.clone()),
        domain::FileEntryId(local.to_owned()),
    )
    .encode()
    .0;
    let operation_id = request.operation_id;
    emit_preparing(&app, &operation_id, &file_id);
    let mut last_bytes_written = 0;
    let mut last_total_bytes = None;
    let result = (|| {
        let connection = crate::commands::command_support::get_case_connection(&app_state)?;
        let active = crate::state::case_access::require_active_case(&app_state)?;
        let mut report_progress = |update: FileExtractionProgressUpdate| {
            last_bytes_written = update.bytes_written;
            last_total_bytes = update.total_bytes;
            emit_copy_update(&app, &operation_id, &file_id, update);
        };
        EvidenceService::new(
            app_state.preview_runtime().clone(),
            app_state.bitlocker_runtime().clone(),
        )
        .extract(
            CaseFileExtractionRequest {
                case_conn: &connection,
                case_root: &active.case_root,
                case_id: &active.meta.id,
                file_ref: &request.file_ref,
                destination_path: &request.destination_path,
                overwrite: request.overwrite,
                destination_scope: FileExtractionDestinationScope::External,
            },
            &mut report_progress,
        )
        .map_err(CommandError::from_typed_service_error)
    })();

    emit_terminal(
        &app,
        &operation_id,
        &file_id,
        &result,
        last_bytes_written,
        last_total_bytes,
    );
    result
}
