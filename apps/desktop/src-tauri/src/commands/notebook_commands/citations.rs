use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::notebook::citations::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn add_evidence_citation(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::AddCitationRequest>(&request).and_then(|input| {
            let target = super::codec::citation_target(input.target.as_ref())?;
            let expected = crate::commands::command_support::require_case(&state, &input.case_id)?;
            Ok((input, target, expected))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((input, target, expected)) => {
                super::access::write(state, expected, move |connection, case, root| {
                    app_services::notebook_service::add_citation(
                        connection,
                        root,
                        case,
                        &input.entry_id,
                        target,
                        &input.display_label,
                        input.snippet.as_deref(),
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(super::codec::citation_response(result))
    }
}
