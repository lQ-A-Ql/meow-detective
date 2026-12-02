use tauri::State;
use transport::{
    dto::{StructureRunRequestDto, StructureRunSubmissionResultDto},
    CommandError,
};

use crate::state::AppState;

#[tauri::command]
pub async fn start_structure_run(
    state: State<'_, AppState>,
    request: StructureRunRequestDto,
) -> Result<StructureRunSubmissionResultDto, CommandError> {
    super::support::execute(state.inner().clone(), move |service, active| {
        service
            .start(active, &request)
            .map_err(CommandError::from_typed_service_error)
    })
    .await
}
