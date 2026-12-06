use source_kernel::active_case::ActiveCase;
use structure_runtime::structure_run_query_service::{
    StructureRunQueryError, StructureRunQueryService,
};
use transport::CommandError;

use crate::state::AppState;

pub(super) async fn query<T: Send + 'static>(
    state: AppState,
    operation: impl FnOnce(&StructureRunQueryService, &ActiveCase) -> Result<T, StructureRunQueryError>
        + Send
        + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let _access = state.case_access()?;
        let active = state
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        let active = active.as_ref().ok_or_else(CommandError::no_active_case)?;
        operation(&state.structure_run_queries, active)
            .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

#[cfg(test)]
#[path = "../../../tests/unit/commands/structure_run_queries.rs"]
mod tests;
