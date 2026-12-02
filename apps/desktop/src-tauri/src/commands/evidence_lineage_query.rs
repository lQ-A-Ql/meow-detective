use crate::state::AppState;
use tauri::State;
use transport::{
    dto::evidence_lineage::{EvidenceLineagePageDto, EvidenceLineageRequestDto},
    CommandError,
};

#[tauri::command]
pub async fn get_evidence_lineage(
    state: State<'_, AppState>,
    request: EvidenceLineageRequestDto,
) -> Result<EvidenceLineagePageDto, CommandError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _access = state.case_access()?;
        let active = state
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        let active = active.as_ref().ok_or_else(CommandError::no_active_case)?;
        state
            .evidence_lineage
            .get(active, &request)
            .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
