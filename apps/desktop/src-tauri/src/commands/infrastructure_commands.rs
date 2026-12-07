use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{
    dto::{StorageRangePlanDto, StorageRangePlanRequestDto},
    proto::meow::infrastructure::v1 as wire,
    CommandError,
};

use super::command_support::{get_case_read_connection, require_active_case};
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_infrastructure_graph(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = super::protobuf::decode::<wire::GetInfrastructureGraphRequest>(&request);
    let app_state = state.inner().clone();
    async move {
        let result = tauri::async_runtime::spawn_blocking(move || {
            request?;
            let active = require_active_case(&app_state)?;
            let connection = get_case_read_connection(&app_state)?;
            app_services::infrastructure_graph_service::get_infrastructure_graph(
                &connection,
                &active.case_root,
                &domain::CaseId(active.case_id.clone()),
            )
            .map_err(source_kernel::connection::command_error_from_db)
        })
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|result| result);
        Response::new(transport::infrastructure_graph::response(result))
    }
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
