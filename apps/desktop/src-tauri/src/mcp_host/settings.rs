use domain::mcp::HostPolicy;
use std::io::{Read, Write};
use transport::{mcp_management, proto::meow::mcp::v1 as wire};

use super::McpHostError;
use crate::state::AppState;

pub(super) fn load_settings(state: &AppState) -> Result<HostPolicy, McpHostError> {
    let file = match std::fs::File::open(state.mcp_host_settings_path()) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(HostPolicy::default())
        }
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(32 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 32 * 1024 {
        return Err(McpHostError::SettingsTooLarge);
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes)?;
    if !value
        .get("enabled")
        .is_some_and(serde_json::Value::is_boolean)
    {
        return Err(McpHostError::Policy(
            app_services::mcp_host_service::McpHostServiceError::InvalidInput,
        ));
    }
    let message: wire::HostSettings =
        transport::proto_json::from_value("meow.mcp.v1.HostSettings", value)?;
    Ok(mcp_management::policy(message))
}

pub(super) fn persist_settings(state: &AppState, policy: &HostPolicy) -> Result<(), McpHostError> {
    let path = state.mcp_host_settings_path();
    let parent = path.parent().ok_or(McpHostError::State)?;
    std::fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    let mut value = transport::proto_json::to_value(
        "meow.mcp.v1.HostSettings",
        &mcp_management::settings_message(policy.clone()),
    )?;
    value["enabled"] = policy.enabled.into();
    value["disabledTools"] = serde_json::to_value(&policy.disabled_tools)?;
    temporary.write_all(&serde_json::to_vec_pretty(&value)?)?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(path)
        .map_err(|error| McpHostError::Io(error.error))?;
    Ok(())
}
