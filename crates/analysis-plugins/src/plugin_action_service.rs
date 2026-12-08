//! List a loaded plugin's self-described actions.

use crate::plugin_loader::{self, PluginExtractor};
use artifacts_core::ArtifactExtractor;
use domain::analysis_query::PluginActionDescriptorDto;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use serde_json::Value;

/// Errors of the plugin action channel and its consumers.
#[derive(Debug, thiserror::Error)]
pub enum PluginActionError {
    #[error("{0} not found: {1}")]
    NotFound(&'static str, String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    /// The plugin reported a failure through the action channel. The
    /// message is plugin-sourced; action contracts forbid secrets and
    /// sensitive host paths in it.
    #[error("plugin action failed: {0}")]
    Plugin(String),
}

impl ServiceErrorCategory for PluginActionError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::NotFound(_, _) | Self::InvalidInput(_) => ErrorCategory::Validation,
            Self::Plugin(_) => ErrorCategory::External,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        matches!(self, Self::Plugin(_)).then_some(true)
    }
}

/// The plugin's self-described action list (empty when the plugin does not
/// export the action channel — graceful degradation, never an error).
pub fn list_plugin_actions(
    plugin_id: &str,
) -> Result<Vec<PluginActionDescriptorDto>, PluginActionError> {
    if plugin_id.trim().is_empty() {
        return Err(PluginActionError::InvalidInput(
            "pluginId must not be blank".to_string(),
        ));
    }
    let plugin = find_plugin(plugin_id)?;
    let value = plugin
        .describe_actions()
        .map_err(PluginActionError::Plugin)?;
    let actions = value.as_array().cloned().unwrap_or_default();
    Ok(actions.iter().filter_map(parse_descriptor).collect())
}

fn find_plugin(plugin_id: &str) -> Result<PluginExtractor, PluginActionError> {
    plugin_loader::load_all_report()
        .plugins
        .into_iter()
        .find(|plugin| plugin.id() == plugin_id)
        .ok_or_else(|| PluginActionError::NotFound("Plugin", plugin_id.to_string()))
}

/// Parse one `describe` element tolerantly: entries without `id`/`label`
/// strings are dropped rather than failing the whole listing.
fn parse_descriptor(value: &Value) -> Option<PluginActionDescriptorDto> {
    let id = value.get("id")?.as_str()?.to_string();
    let label = value.get("label")?.as_str()?.to_string();
    let description = value
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_string);
    let input_kind = value
        .get("inputKind")
        .and_then(Value::as_str)
        .unwrap_or("none")
        .to_string();
    Some(PluginActionDescriptorDto {
        id,
        label,
        description,
        input_kind,
    })
}

#[cfg(test)]
#[path = "../tests/unit/plugin_action_service.rs"]
mod tests;
