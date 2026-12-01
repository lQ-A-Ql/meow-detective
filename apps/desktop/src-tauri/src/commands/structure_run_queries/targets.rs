use crate::state::AppState;
use tauri::State;
use transport::{
    dto::{StructureRunPageRequestDto, StructureTargetPageDto},
    CommandError,
};

#[tauri::command]
pub async fn list_structure_targets(
    state: State<'_, AppState>,
    request: StructureRunPageRequestDto,
) -> Result<StructureTargetPageDto, CommandError> {
    super::support::query(state.inner().clone(), move |service, active| {
        service.list_targets(active, &request)
    })
    .await
}
