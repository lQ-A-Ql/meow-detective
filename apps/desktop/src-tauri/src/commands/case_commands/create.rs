use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::proto::meow::cases::v1 as wire;

use crate::state as case_lifecycle;
use crate::state::AppState;

#[tauri::command(async)]
pub fn create_case(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input =
        super::super::protobuf::decode::<wire::CreateCaseRequest>(&request).and_then(|input| {
            Ok((
                transport::cases::case_root(input.case_root)?,
                transport::cases::case_name(input.name)?,
                input.examiner,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((root, name, examiner)) => {
                case_lifecycle::create(state, app, root, name, examiner).await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::cases::create_response(result))
    }
}
