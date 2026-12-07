use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::notebook::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn update_notebook_entry(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::UpdateEntryRequest>(&request).and_then(|input| {
            let status = input.status.map(super::codec::status).transpose()?;
            let expected = crate::commands::command_support::require_case(&state, &input.case_id)?;
            Ok((input, status, expected))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((input, status, expected)) => {
                super::access::write(state, expected, move |connection, case, _| {
                    app_services::notebook_service::update_entry(
                        connection,
                        case,
                        &input.entry_id,
                        input.title.as_deref(),
                        input.body_markdown.as_deref(),
                        input.tags.as_ref().map(|tags| tags.values.as_slice()),
                        status.as_ref(),
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(super::codec::entry_response(result))
    }
}
