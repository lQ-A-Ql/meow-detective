use crate::{
    commands::{command_support::require_case, protobuf},
    state::AppState,
};
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{
    proto::meow::structure::submission::v1 as wire, structure_runs as codec, CommandError,
};

#[tauri::command(async)]
pub fn plan_structure_run(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = protobuf::decode::<wire::PlanRunRequest>(&request)
        .and_then(codec::plan_request)
        .and_then(|input| {
            let expected = require_case(&state, &input.submission.case_id)?;
            Ok((input, expected))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((input, expected)) => {
                super::support::execute(state, expected, move |service, active| {
                    service
                        .plan(active, &input)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::summary_response(result))
    }
}
