use super::get_case_connection;
use crate::state::require_active_case;
use crate::state::ActiveCaseSnapshot;
use crate::state::AppState;
use transport::CommandError;

pub(crate) async fn run_active_case_command<T, F>(
    state: AppState,
    operation: F,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(
            &mut app_services::cases::CaseWriteSession,
            &ActiveCaseSnapshot,
        ) -> Result<T, CommandError>
        + Send
        + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let mut connection = get_case_connection(&state)?;
        let active = require_active_case(&state)?;
        operation(connection.session_mut(), &active)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

pub(crate) async fn run_bound_case_write_command<T, F>(
    state: AppState,
    expected: ActiveCaseSnapshot,
    operation: F,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(
            &mut app_services::cases::CaseWriteSession,
            &ActiveCaseSnapshot,
        ) -> Result<T, CommandError>
        + Send
        + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let active = require_active_case(&state)?;
        if active.case_id != expected.case_id || active.session_id != expected.session_id {
            return Err(CommandError::conflict("Case context changed"));
        }
        let mut connection = get_case_connection(&state)?;
        operation(connection.session_mut(), &expected)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
