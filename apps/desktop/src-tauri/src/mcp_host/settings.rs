use domain::mcp::HostPolicy;
use mcp_adapter::HostSettingsError;
use std::path::Path;

use super::McpHostError;

pub(super) fn load_settings(path: &Path) -> Result<HostPolicy, McpHostError> {
    mcp_adapter::load_host_settings(path).map_err(map_settings_error)
}

pub(super) fn persist_settings(path: &Path, policy: &HostPolicy) -> Result<(), McpHostError> {
    mcp_adapter::persist_host_settings(path, policy).map_err(map_settings_error)
}

fn map_settings_error(error: HostSettingsError) -> McpHostError {
    match error {
        HostSettingsError::MissingParent => McpHostError::State,
        HostSettingsError::Io(error) => McpHostError::Io(error),
        HostSettingsError::Json(error) => McpHostError::Json(error),
        HostSettingsError::ProtoJson(error) => McpHostError::ProtoJson(error),
        HostSettingsError::TooLarge => McpHostError::SettingsTooLarge,
        HostSettingsError::Policy(error) => McpHostError::Policy(error),
    }
}
