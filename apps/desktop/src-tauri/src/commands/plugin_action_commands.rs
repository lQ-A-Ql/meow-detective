//! List self-described plugin actions.

use app_services::plugin_action_service;
use transport::{commands::ListPluginActionsRequest, dto::PluginActionDescriptorDto, CommandError};

#[tauri::command]
pub async fn list_plugin_actions(
    request: ListPluginActionsRequest,
) -> Result<Vec<PluginActionDescriptorDto>, CommandError> {
    request.validate().map_err(CommandError::invalid_input)?;
    tauri::async_runtime::spawn_blocking(move || {
        plugin_action_service::list_plugin_actions(&request.plugin_id)
            .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
