use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

#[tauri::command(async)]
pub fn get_document_preview(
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
                            .document_preview(connection, root, case, handle)
                            .map_err(CommandError::from_typed_service_error)
                    },
                )
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::preview::content::document_response(result))
    }
}
