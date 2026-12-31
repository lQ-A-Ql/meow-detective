use app_services::analysis as analysis_service;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

use super::support::{batch_request, case_request, run_bound_read};
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_import_batch_summary(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = batch_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, batch_id)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_import_batch_summary(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &batch_id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::import_batch(result))
    }
}

#[tauri::command(async)]
pub fn list_import_batches(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = case_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok(active) => {
                run_bound_read(state, active, |connection, active| {
                    analysis_service::list_import_batches(connection, &active.meta.id)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::import_batches(result))
    }
}
