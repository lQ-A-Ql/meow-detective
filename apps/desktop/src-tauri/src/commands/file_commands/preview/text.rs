use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::preview::content::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn get_text_preview(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::TextPreviewRequest>(&request).and_then(|input| {
            if input.handle_id.trim().is_empty() {
                Err(CommandError::invalid_input("handleId is required"))
            } else {
                Ok(input)
            }
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(input) => {
                super::execution::execute(
                    state,
                    input.handle_id,
                    move |service, connection, root, case, handle| {
                        service
                            .text_preview(
                                connection,
                                root,
                                case,
                                handle,
                                input.max_bytes.map(|value| value as usize),
                            )
                            .map_err(CommandError::from_typed_service_error)
                    },
                )
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::preview::content::text_response(result))
    }
}
