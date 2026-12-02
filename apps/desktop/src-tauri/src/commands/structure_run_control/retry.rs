use tauri::State;
use transport::{
    dto::{StructureRunRetryRequestDto, StructureRunSubmissionResultDto},
    CommandError,
};

use crate::state::AppState;

#[tauri::command]
pub async fn retry_structure_run(
    state: State<'_, AppState>,
    request: StructureRunRetryRequestDto,
) -> Result<StructureRunSubmissionResultDto, CommandError> {
    super::support::execute(state.inner().clone(), move |service, active| {
        service
            .retry(active, &request)
            .map_err(CommandError::from_typed_service_error)
    })
    .await
}
