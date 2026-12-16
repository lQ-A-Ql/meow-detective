use app_services::evidence::EvidenceService;
use domain::{evidence_io::BoundFilePreview, CaseId};
use tauri::ipc::Request;
use transport::{proto::meow::preview::content::v1 as wire, CommandError};

use crate::state::AppState;

pub(in crate::commands::file_commands) fn request(
    request: &Request<'_>,
) -> Result<String, CommandError> {
    let request = crate::commands::protobuf::decode::<wire::PreviewSessionRequest>(request)?;
    if request.handle_id.trim().is_empty() {
        return Err(CommandError::invalid_input("handleId is required"));
    }
    Ok(request.handle_id)
}

pub(in crate::commands::file_commands) async fn execute<T: Send + 'static>(
    state: AppState,
    handle_id: String,
    operation: impl FnOnce(
            &EvidenceService,
            &persistence_sqlite::CaseReadSession,
            &std::path::Path,
            &CaseId,
            &str,
        ) -> Result<BoundFilePreview<T>, CommandError>
        + Send
        + 'static,
) -> Result<BoundFilePreview<T>, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let connection = crate::commands::command_support::get_case_read_connection(&state)?;
        let active = crate::state::case_access::require_active_case(&state)?;
        let service = EvidenceService::new(
            state.preview_runtime().clone(),
            state.bitlocker_runtime().clone(),
        );
        operation(
            &service,
            connection.session(),
            &active.case_root,
            &active.meta.id,
            &handle_id,
        )
    })
    .await
    .map_err(CommandError::from_join_error)
    .and_then(|result| result)
}
