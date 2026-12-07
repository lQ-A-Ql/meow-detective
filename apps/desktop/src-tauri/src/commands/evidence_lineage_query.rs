use crate::{
    commands::{command_support::require_case, protobuf},
    state::AppState,
};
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
                let _access = expected._access;
                let active = state
                    .active_case
                    .lock()
                    .map_err(|error| CommandError::from_lock_error("Case", error))?;
                let active = active.as_ref().ok_or_else(CommandError::no_active_case)?;
                if active.meta.id.0 != expected.case_id || active.session_id != expected.session_id
                {
                    return Err(CommandError::conflict("Case context changed"));
                }
                state
                    .evidence_lineage
                    .get(active, &input, transport::lineage::sizing())
                    .map_err(CommandError::from_typed_service_error)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|result| result),
            Err(error) => Err(error),
        };
        Response::new(transport::lineage::response(result))
    }
}
