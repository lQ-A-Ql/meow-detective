use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

use super::support::{case_request, run_bound_read};
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_v3_governance_snapshot(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = case_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok(active) => {
                run_bound_read(state, active, |connection, active| {
                    app_services::cases::get_v3_governance_snapshot_for_case_read_only(
                        connection,
                        &active.case_root,
                        &active.case_id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::governance_snapshot(result))
    }
}

#[tauri::command(async)]
pub fn get_case_overview_snapshot(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = case_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok(active) => {
                run_bound_read(state, active, |connection, active| {
                    app_services::cases::get_case_overview_snapshot_for_case_read_only(
                        connection,
                        &active.case_root,
                        &active.case_id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::case_overview(result))
    }
}
