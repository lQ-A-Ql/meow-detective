//! Commands for unified import submission and cancellation.

use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::proto::meow::imports::v1 as wire;

use crate::state::AppState;

/// Tauri command: Import a data source into the current case.
#[tauri::command(async)]
pub fn import_data_source(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<wire::ImportDataSourceRequest>(&request)
        .and_then(|input| {
            transport::imports::validate_request(&input)?;
            let active = crate::state::require_case(state.inner(), &input.case_id)?;
            Ok((input, active))
        });
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok((input, active)) => {
                super::schedule::import_data_source(state, app, input, active).await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::imports::import_response(result))
    }
}
