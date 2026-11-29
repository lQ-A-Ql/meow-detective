use tauri::State;
use transport::{
    dto::{InfrastructureGraphDto, StorageRangePlanDto, StorageRangePlanRequestDto},
    CommandError,
};

use super::command_support::{get_case_read_connection, require_active_case};
use crate::state::AppState;

#[tauri::command]
pub async fn get_infrastructure_graph(
    state: State<'_, AppState>,
) -> Result<InfrastructureGraphDto, CommandError> {
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let active = require_active_case(&app_state)?;
        let connection = get_case_read_connection(&app_state)?;
        app_services::infrastructure_graph_service::get_infrastructure_graph_read_only(
            &connection,
            &active.case_root,
            &domain::CaseId(active.case_id.clone()),
        )
        .map_err(app_services::connection::command_error_from_db)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

#[tauri::command]
pub async fn get_storage_range_plan(
    state: State<'_, AppState>,
    request: StorageRangePlanRequestDto,
) -> Result<StorageRangePlanDto, CommandError> {
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let active = require_active_case(&app_state)?;
        let connection = get_case_read_connection(&app_state)?;
        app_services::storage_range_service::get_storage_range_plan(
            &connection,
            &active.case_root,
            &domain::CaseId(active.case_id.clone()),
            &request,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
