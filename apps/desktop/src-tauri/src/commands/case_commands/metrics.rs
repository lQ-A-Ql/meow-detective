use tauri::{AppHandle, State};
use transport::{
    commands::{GetNestedEvidenceLineageRequest, MaterializeNestedEvidenceRequest},
    dto::NestedEvidenceLineageDto,
    CommandError,
};

use crate::state::AppState;

mod sources;
pub use sources::{get_case_metrics, get_data_sources, get_recent_objects, rename_data_source};

#[tauri::command]
pub async fn get_nested_evidence_lineage(
    state: State<'_, AppState>,
    request: GetNestedEvidenceLineageRequest,
) -> Result<Vec<NestedEvidenceLineageDto>, CommandError> {
    request.validate().map_err(CommandError::invalid_input)?;
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(active) = crate::commands::command_support::snapshot_active_case(&app_state)?
        else {
            return Ok(vec![]);
        };
        let conn = crate::commands::command_support::get_case_read_connection(&app_state)?;
        app_services::nested_evidence_service::list_for_parent(
            &conn,
            &active.case_root,
            &active.meta.id,
            &request.parent_data_source_id,
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

#[tauri::command]
pub async fn materialize_nested_evidence(
    state: State<'_, AppState>,
    app: AppHandle,
    request: MaterializeNestedEvidenceRequest,
) -> Result<transport::dto::EvidenceTaskDto, CommandError> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::evidence_task_jobs::start(
            state,
            app,
            transport::dto::EvidenceTaskRequestDto::NestedImport(request),
        )
    })
    .await
    .map_err(CommandError::from_join_error)?
}
