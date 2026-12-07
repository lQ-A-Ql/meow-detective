use crate::{
    commands::{command_support::require_case, protobuf},
    state::AppState,
};
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::structure::query::v1 as wire, structure_runs as codec};

#[tauri::command(async)]
pub fn list_structure_activities(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = protobuf::decode::<wire::RunPageRequest>(&request)
        .and_then(codec::page_request)
        .and_then(|input| {
            let expected = require_case(&state, &input.case_id)?;
            Ok((input, expected))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((input, expected)) => {
                super::support::query(state, expected, move |service, active| {
                    service.list_activities(active, &input, codec::activity_sizing())
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::activities_response(result))
    }
}
