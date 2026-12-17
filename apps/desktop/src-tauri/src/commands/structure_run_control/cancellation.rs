use crate::commands::protobuf;
use crate::state::require_case;
use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::structure::v1 as wire, structure_runs as codec, CommandError};

#[tauri::command(async)]
pub fn cancel_structure_run(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = protobuf::decode::<wire::CancelRunRequest>(&request)
        .and_then(codec::cancel_request)
        .and_then(|input| {
            let expected = require_case(&state, &input.case_id)?;
            let app = state.app_handle();
            let mut runtime = crate::post_import_scheduler::runtime(&state, app.as_ref());
            runtime.capabilities = super::support::capabilities(&state, &input.case_id)?;
            Ok((input, expected, runtime))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((input, expected, runtime)) => {
                super::support::execute(state, expected, move |service, active| {
                    runtime
                        .cancel_structure_run(service, active, &input)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::summary_response(result))
    }
}
