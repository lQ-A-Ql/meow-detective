use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::preview::registry::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn browse_registry_key(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = crate::commands::protobuf::decode::<wire::RegistryPreviewRequest>(&request)
        .and_then(|input| {
            if input.handle_id.trim().is_empty() || input.key_path.len() > 4096 {
                return Err(CommandError::invalid_input(
                    "registry preview request is invalid",
                ));
            }
            Ok(input)
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(input) => {
                super::preview::execution::execute(
                    state,
                    input.handle_id,
                    move |service, connection, root, case, handle| {
                        service
                            .registry_preview(connection, root, case, handle, &input.key_path)
                            .map_err(CommandError::from_typed_service_error)
                    },
                )
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::preview::registry::response(result))
    }
}
