use tauri::State;
use transport::{
    dto::{StructureRunCancelRequestDto, StructureRunSummaryDto},
    CommandError,
};

use crate::state::AppState;

#[tauri::command]
pub async fn cancel_structure_run(
    state: State<'_, AppState>,
    request: StructureRunCancelRequestDto,
) -> Result<StructureRunSummaryDto, CommandError> {
    super::support::execute(state.inner().clone(), move |service, active| {
        service
            .cancel(active, &request)
            .map_err(CommandError::from_typed_service_error)
    })
    .await
}
