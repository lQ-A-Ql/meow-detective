use crate::state::AppState;
use tauri::State;
use transport::{
    dto::{StructureRunInputDto, StructureRunInputRequestDto},
    CommandError,
};

#[tauri::command]
pub async fn get_structure_run_input(
    state: State<'_, AppState>,
    request: StructureRunInputRequestDto,
) -> Result<StructureRunInputDto, CommandError> {
    super::support::query(state.inner().clone(), move |service, active| {
        service.get_input(active, &request)
    })
    .await
}
