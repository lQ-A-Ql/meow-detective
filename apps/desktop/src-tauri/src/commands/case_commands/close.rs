use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::proto::meow::cases::v1 as wire;

use crate::state::{case_lifecycle, AppState};

#[tauri::command(async)]
pub fn close_case(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input =
        super::super::protobuf::decode::<wire::CloseCaseRequest>(&request).and_then(|input| {
            case_lifecycle::transition::require_case_identity(state.inner(), &input.case_id)
        });
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok(expected) => case_lifecycle::close(state, app, expected).await,
            Err(error) => Err(error),
        };
        Response::new(transport::cases::close_response(result))
    }
}
