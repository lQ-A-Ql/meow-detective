use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

use super::command_support::run_bound_case_read_command;
use crate::state::require_case;
use crate::state::AppState;

#[tauri::command(async)]
pub fn list_evidence_digests(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = crate::commands::protobuf::decode::<
        transport::proto::meow::digest::v1::ListDigestResultsRequest,
    >(&request)
    .and_then(|request| {
        let active = require_case(state.inner(), &request.case_id)?;
        let request = transport::digest_results::request(request, &active.case_id)?;
        Ok((active, request))
    });
    let app_state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_case_read_command(app_state, active, move |conn, active| {
                    app_services::evidence::list_digest_results(
                        conn,
                        &active.case_root,
                        &active.meta.id,
                        request,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::digest_results::response(result))
    }
}
