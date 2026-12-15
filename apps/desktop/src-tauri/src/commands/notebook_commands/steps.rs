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
            let expected = crate::state::case_access::require_case(&state, &input.case_id)?;
            let filters = domain::notebook::StepFilters {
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
            Ok((filters, cursor, expected)) => tauri::async_runtime::spawn_blocking(move || {
                state.with_case_read_session(&expected, |session| {
                    app_services::notebook_service::list_steps(
                        session,
                        &expected.case_id,
                        &filters,
                        cursor.as_deref(),
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|result| result),
            Err(error) => Err(error),
        };
        Response::new(super::codec::steps_response(result))
    }
}
