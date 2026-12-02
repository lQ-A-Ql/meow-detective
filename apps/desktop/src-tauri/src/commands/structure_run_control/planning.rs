use tauri::State;
use transport::{
    dto::{StructureRunSubmissionDto, StructureRunSummaryDto},
    CommandError,
};

use crate::state::AppState;

#[tauri::command]
pub async fn plan_structure_run(
    state: State<'_, AppState>,
    request: StructureRunSubmissionDto,
) -> Result<StructureRunSummaryDto, CommandError> {
    super::support::execute(state.inner().clone(), move |service, active| {
        service
            .plan(active, &request)
            .map_err(CommandError::from_typed_service_error)
    })
    .await
}
