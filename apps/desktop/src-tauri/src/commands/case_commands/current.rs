use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::cases::v1 as wire, CommandError};

use crate::state::AppState;

#[tauri::command]
pub fn get_current_case(state: State<AppState>, request: Request<'_>) -> Response {
    let result =
        super::super::protobuf::decode::<wire::GetCurrentCaseRequest>(&request).and_then(|_| {
            let guard = state
                .active_case
                .lock()
                .map_err(|error| CommandError::from_lock_error("Case", error))?;
            Ok(guard.as_ref().map(|active| active.meta.clone()))
        });
    Response::new(transport::cases::current_response(result))
}
