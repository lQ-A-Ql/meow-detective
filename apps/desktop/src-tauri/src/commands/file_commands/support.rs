use crate::commands::command_support::get_case_connection;
use crate::state::case_access::{require_active_case, ActiveCaseSnapshot};
use crate::state::AppState;
use transport::CommandError;

pub(super) async fn run_active_case_command<T, F>(
    app_state: AppState,
    operation: F,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(&rusqlite::Connection, &ActiveCaseSnapshot) -> Result<T, CommandError>
        + Send
        + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let connection = get_case_connection(&app_state)?;
        let active = require_active_case(&app_state)?;
        operation(&connection, &active)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

pub(super) use crate::commands::command_support::{
    run_case_read_command as run_read_case_command,
    run_optional_case_read_command as run_optional_read_case_command,
};

pub(super) fn persist_file_extract_audit(
    connection: &rusqlite::Connection,
    case_id: Option<&str>,
    file_id: &str,
    details: serde_json::Value,
) -> Result<(), CommandError> {
    app_services::evidence::EvidenceService::record_extraction_audit(
        connection, case_id, file_id, &details,
    )
    .map_err(CommandError::from_typed_service_error)
}
