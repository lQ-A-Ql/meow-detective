use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::proto::meow::cases::v1 as wire;

use crate::state::AppState;

#[tauri::command]
pub fn get_current_case(state: State<AppState>, request: Request<'_>) -> Response {
    let result = super::super::protobuf::decode::<wire::GetCurrentCaseRequest>(&request)
        .and_then(|_| state.current_case_meta());
    Response::new(transport::cases::current_response(result))
}
