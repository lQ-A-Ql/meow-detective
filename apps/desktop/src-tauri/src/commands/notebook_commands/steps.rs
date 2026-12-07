use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::notebook::steps::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn list_investigation_steps(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::ListStepsRequest>(&request).and_then(|input| {
            let expected = crate::commands::command_support::require_case(&state, &input.case_id)?;
            let filters = persistence_sqlite::repositories::notebook_repo::StepFilters {
                step_kind: input.step_kind,
                success: input.success,
                limit: input.limit,
                after: None,
            };
            Ok((filters, input.cursor, expected))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((filters, cursor, expected)) => {
                super::access::read(state, expected, move |connection, case, _| {
                    app_services::notebook_service::list_steps(
                        connection,
                        case,
                        &filters,
                        cursor.as_deref(),
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(super::codec::steps_response(result))
    }
}
