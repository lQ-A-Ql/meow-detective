use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::notebook::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn create_notebook_entry(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::CreateEntryRequest>(&request).and_then(|input| {
            let expected = crate::commands::command_support::require_case(&state, &input.case_id)?;
            Ok((input, expected))
        });
    let state = state.inner().clone();
    async move { Response::new(super::codec::entry_response(create(state, decoded).await)) }
}

async fn create(
    state: AppState,
    decoded: Result<
        (
            wire::CreateEntryRequest,
            crate::commands::command_support::ActiveCaseSnapshot,
        ),
        CommandError,
    >,
) -> Result<domain::NotebookEntry, CommandError> {
    let (input, expected) = decoded?;
    let kind = super::codec::entry_type(input.entry_type)?;
    let status = super::codec::status(input.status)?;
    super::access::write(state, expected, move |connection, case, _| {
        app_services::notebook_service::create_entry(
            connection,
            case,
            &input.author,
            &kind,
            &input.title,
            &input.body_markdown,
            &input.tags,
            &status,
            input.parent_id.as_deref(),
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await
}
