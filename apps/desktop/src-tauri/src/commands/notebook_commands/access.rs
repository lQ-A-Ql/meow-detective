use crate::state::case_access::ActiveCaseSnapshot;
use crate::{
    commands::command_support::{get_case_connection, run_bound_case_read_command},
    state::AppState,
};
use std::path::Path;
use transport::CommandError;

pub(super) async fn write<T: Send + 'static>(
    state: AppState,
    expected: ActiveCaseSnapshot,
    operation: impl FnOnce(&mut persistence_sqlite::CaseWriteSession, &str, &Path) -> Result<T, CommandError>
        + Send
        + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let _case_access = expected._access;
        let mut connection = get_case_connection(&state)?;
        operation(
            connection.session_mut(),
            &expected.case_id,
            &expected.case_root,
        )
    })
    .await
    .map_err(CommandError::from_join_error)
    .and_then(|result| result)
}

pub(super) async fn read<T: Send + 'static>(
    state: AppState,
    expected: ActiveCaseSnapshot,
    operation: impl FnOnce(&mut persistence_sqlite::CaseReadSession, &str, &Path) -> Result<T, CommandError>
        + Send
        + 'static,
) -> Result<T, CommandError> {
    run_bound_case_read_command(state, expected, move |connection, active| {
        operation(connection, &active.case_id, &active.case_root)
    })
    .await
}

#[cfg(test)]
#[path = "../../../tests/unit/commands/notebook_access.rs"]
mod tests;
