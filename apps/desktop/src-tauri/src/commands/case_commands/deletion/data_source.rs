use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::proto::meow::cases::v1 as wire;

use crate::state as case_lifecycle;
use crate::state::AppState;

#[tauri::command(async)]
pub fn delete_data_source(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::super::super::protobuf::decode::<wire::DeleteDataSourceRequest>(&request)
        .and_then(|input| {
            Ok((
                case_lifecycle::require_case_identity(state.inner(), &input.case_id)?,
                transport::cases::source_id(input.data_source_id)?,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((expected, source)) => {
                case_lifecycle::delete_source(state, app, source, expected).await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::cases::delete_source_response(result))
    }
}
