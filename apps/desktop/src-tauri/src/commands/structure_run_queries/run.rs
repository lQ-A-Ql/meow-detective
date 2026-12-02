use crate::state::AppState;
use tauri::State;
use transport::{
    dto::{StructureRunRequestDto, StructureRunSummaryDto},
    CommandError,
};

#[tauri::command]
pub async fn get_structure_run(
    state: State<'_, AppState>,
    request: StructureRunRequestDto,
) -> Result<StructureRunSummaryDto, CommandError> {
    super::support::query(state.inner().clone(), move |service, active| {
        service.get_run(active, &request)
    })
    .await
}
