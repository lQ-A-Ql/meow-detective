use source_kernel::active_case::ActiveCase;
use structure_runtime::structure_run_control_service::StructureRunControlService;
use transport::CommandError;

use crate::state::AppState;

pub(super) async fn execute<T: Send + 'static>(
    state: AppState,
    operation: impl FnOnce(&StructureRunControlService, &ActiveCase) -> Result<T, CommandError>
        + Send
        + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let _access = state.case_access()?;
        let guard = state
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        let active = guard.as_ref().ok_or_else(CommandError::no_active_case)?;
        operation(&state.structure_run_controls, active)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
