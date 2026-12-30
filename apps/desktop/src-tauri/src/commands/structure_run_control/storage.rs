use crate::commands::protobuf;
use crate::state::{require_case, AppState};
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::structure::v1 as wire, structure_runs as codec, CommandError};

#[tauri::command(async)]
pub fn discover_storage(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = protobuf::decode::<wire::DiscoverStorageRequest>(&request).and_then(|input| {
        let expected = require_case(&state, &input.case_id)?;
        let capabilities = super::support::capabilities(&state, &input.case_id)?;
        let captures = input
            .captures
            .into_iter()
            .map(codec::capture_input)
            .collect::<Result<Vec<_>, _>>()?;
        let selection = codec::storage_selection(
            input
                .selection
                .ok_or_else(|| CommandError::invalid_input("Missing storage selection"))?,
        )?;
        Ok((
            input.client_request_key,
            captures,
            selection,
            expected,
            capabilities,
        ))
    });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((key, captures, selection, expected, capabilities)) => {
                super::support::execute(state, expected, move |service, active| {
                    service
                        .discover_storage(active, captures, selection, key, capabilities)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::reference_response(result))
    }
}
