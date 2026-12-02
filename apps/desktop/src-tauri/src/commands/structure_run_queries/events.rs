use crate::state::AppState;
use tauri::State;
use transport::{
    dto::{StructureRunEventPageDto, StructureRunPageRequestDto},
    CommandError,
};

#[tauri::command]
pub async fn list_structure_run_events(
    state: State<'_, AppState>,
    request: StructureRunPageRequestDto,
) -> Result<StructureRunEventPageDto, CommandError> {
    super::support::query(state.inner().clone(), move |service, active| {
        service.list_events(active, &request)
    })
    .await
}
