use crate::commands::protobuf;
use crate::state::require_case;
use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::lineage::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn get_evidence_lineage(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = protobuf::decode::<wire::ReadLineageRequest>(&request)
        .and_then(transport::lineage::request)
        .and_then(|input| {
            let expected = require_case(&state, input.subject.case_id())?;
            Ok((input, expected))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((input, expected)) => tauri::async_runtime::spawn_blocking(move || {
                state.with_active_case(&expected, |active| {
                    state
                        .evidence_lineage()
                        .get(active, &input, transport::lineage::sizing())
                        .map_err(CommandError::from_typed_service_error)
                })
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|result| result),
            Err(error) => Err(error),
        };
        Response::new(transport::lineage::response(result))
    }
}
