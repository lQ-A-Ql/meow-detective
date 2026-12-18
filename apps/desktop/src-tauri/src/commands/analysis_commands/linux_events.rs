use app_services::analysis as analysis_service;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{analysis::requests, proto::meow::analysis::v1 as wire, CommandError};

use super::support::run_bound_read;
use crate::state::require_case;
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_linux_evidence_events(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = crate::commands::protobuf::decode::<wire::LinuxEvidenceEventsRequest>(&request)
        .and_then(|request| {
            requests::required(&request.import_set_id, "importSetId")?;
            requests::limit(request.limit)?;
            let active = require_case(state.inner(), &request.case_id)?;
            Ok((active, request.import_set_id, request.offset, request.limit))
        });
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, import_set_id, offset, limit)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_linux_evidence_events(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &import_set_id,
                        offset,
                        limit,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::linux_events(result))
    }
}
