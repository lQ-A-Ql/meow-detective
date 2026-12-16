use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::proto::meow::cases::v1 as wire;

use crate::state as case_lifecycle;
use crate::state::AppState;

#[tauri::command(async)]
pub fn delete_case(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::super::super::protobuf::decode::<wire::DeleteCaseRequest>(&request)
        .and_then(|input| transport::cases::case_root(input.case_root));
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok(root) => case_lifecycle::delete(state, app, root).await,
            Err(error) => Err(error),
        };
        Response::new(transport::cases::delete_response(result))
    }
}
