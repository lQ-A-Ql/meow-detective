use crate::state::AppState;
use tauri::State;
use transport::{
    dto::{StructureReceiptDto, StructureReceiptRequestDto},
    CommandError,
};

#[tauri::command]
pub async fn get_structure_receipt(
    state: State<'_, AppState>,
    request: StructureReceiptRequestDto,
) -> Result<StructureReceiptDto, CommandError> {
    super::support::query(state.inner().clone(), move |service, active| {
        service.get_receipt(active, &request)
    })
    .await
}
