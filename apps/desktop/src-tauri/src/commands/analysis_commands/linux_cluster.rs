use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

use super::support::{case_request, run_bound_read, set_request};
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_linux_evidence_set_summary(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = set_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, import_set_id)) => {
                run_bound_read(state, active, move |connection, active| {
                    source_reconstruction::cluster_service::get_linux_evidence_set_summary(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &import_set_id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::linux_set(result))
    }
}

#[tauri::command(async)]
pub fn list_linux_evidence_sets(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = case_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok(active) => {
                run_bound_read(state, active, |connection, active| {
                    source_reconstruction::cluster_service::list_linux_evidence_sets(
                        connection,
                        &active.meta.id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::linux_sets(result))
    }
}
