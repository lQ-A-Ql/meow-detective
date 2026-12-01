use crate::state::AppState;
use tauri::State;
use transport::{
    dto::{StructureActivityPageDto, StructureRunPageRequestDto},
    CommandError,
};

#[tauri::command]
pub async fn list_structure_activities(
    state: State<'_, AppState>,
    request: StructureRunPageRequestDto,
) -> Result<StructureActivityPageDto, CommandError> {
    super::support::query(state.inner().clone(), move |service, active| {
        service.list_activities(active, &request)
    })
    .await
}
