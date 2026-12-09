use source_kernel::active_case::ActiveCase;
use structure_runtime::structure_run_query_service::{
    StructureRunQueryError, StructureRunQueryService,
};
use transport::CommandError;

use crate::state::case_access::ActiveCaseSnapshot;
use crate::state::AppState;

pub(super) async fn query<T: Send + 'static>(
    state: AppState,
    expected: ActiveCaseSnapshot,
    operation: impl FnOnce(&StructureRunQueryService, &ActiveCase) -> Result<T, StructureRunQueryError>
        + Send
        + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        state.with_active_case(&expected, |active| {
            operation(state.structure_run_queries(), active)
                .map_err(CommandError::from_typed_service_error)
        })
    })
    .await
    .map_err(CommandError::from_join_error)?
}
