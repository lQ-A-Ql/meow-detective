use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::jobs::v1 as wire, CommandError};

use super::command_support::run_bound_case_read_command;
use crate::state::case_access::require_case;
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_jobs_snapshot(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode::<wire::JobsSnapshotRequest>(&request)
        .and_then(|input| require_case(&state, &input.case_id));
    let app_state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(expected) => {
                run_bound_case_read_command(app_state, expected, |conn, _| {
                    app_services::job_service::get_job_activity_from_db(conn)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::jobs::snapshot_response(result))
    }
}
