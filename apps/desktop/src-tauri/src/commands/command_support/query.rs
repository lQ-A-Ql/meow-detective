use super::get_case_read_connection;
use crate::state::require_active_case;
use crate::state::snapshot_active_case;
use crate::state::ActiveCaseSnapshot;
use crate::state::AppState;
use app_services::cases::CaseReadSession;
use transport::CommandError;

/// Execute a query on an opaque read-only case session while retaining the case lease.
pub(crate) async fn run_case_read_command<T, F>(
    app_state: AppState,
    operation: F,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(&mut CaseReadSession, &ActiveCaseSnapshot) -> Result<T, CommandError>
        + Send
        + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let active = require_active_case(&app_state)?;
        let mut connection = get_case_read_connection(&app_state)?;
        operation(connection.session_mut(), &active)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

pub(crate) async fn run_bound_case_read_command<T, F>(
    app_state: AppState,
    active: ActiveCaseSnapshot,
    operation: F,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(&mut CaseReadSession, &ActiveCaseSnapshot) -> Result<T, CommandError>
        + Send
        + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        app_state.with_case_read_session(&active, |session| operation(session, &active))
    })
    .await
    .map_err(CommandError::from_join_error)?
}

pub(crate) async fn run_optional_case_read_command<T, F>(
    app_state: AppState,
    empty: T,
    operation: F,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(&mut CaseReadSession, &ActiveCaseSnapshot) -> Result<T, CommandError>
        + Send
        + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let Some(active) = snapshot_active_case(&app_state)? else {
            return Ok(empty);
        };
        app_state.with_case_read_session(&active, |session| operation(session, &active))
    })
    .await
    .map_err(CommandError::from_join_error)?
}
