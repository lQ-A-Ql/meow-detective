use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

#[tauri::command(async)]
pub fn inspect_ntfs_file(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::preview::execution::request(&request);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(handle) => {
                super::preview::execution::execute(
                    state,
                    handle,
                    |service, connection, root, case, handle| {
                        service
                            .ntfs_preview(connection, root, case, handle)
                            .map_err(CommandError::from_typed_service_error)
                    },
                )
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(super::preview::codec::ntfs::response(result))
    }
}
