use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

#[tauri::command(async)]
pub fn analyze_image_steg(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::execution::request(&request);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(handle) => {
                super::execution::execute(
                    state,
                    handle,
                    |service, connection, root, case, handle| {
                        service
                            .image_steg_preview(connection, root, case, handle)
                            .map_err(CommandError::from_typed_service_error)
                    },
                )
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::preview::steg::response(result))
    }
}
