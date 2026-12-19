//! List self-described plugin actions.

use app_services::analysis as plugin_action_service;
use tauri::ipc::{Request, Response};
use transport::{proto::meow::plugins::actions::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn list_plugin_actions(
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = super::protobuf::decode::<wire::ListPluginActionsRequest>(&request);
    async move {
        let result = match request {
            Ok(request) => match transport::plugin_actions::request(request) {
                Ok(plugin_id) => tauri::async_runtime::spawn_blocking(move || {
                    plugin_action_service::list_plugin_actions(&plugin_id)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
                .map_err(CommandError::from_join_error)
                .and_then(|result| result),
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        };
        Response::new(transport::plugin_actions::response(result))
    }
}
