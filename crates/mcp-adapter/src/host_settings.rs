use domain::mcp::HostPolicy;
use std::{
    io::{Read, Write},
    path::Path,
};
use transport::{mcp_management, proto::meow::mcp::v1 as wire};

use crate::McpHostServiceError;

#[derive(Debug, thiserror::Error)]
pub enum HostSettingsError {
    #[error("host settings parent directory is missing")]
    MissingParent,
    #[error("host settings I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("host settings JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("host settings proto JSON error: {0}")]
    ProtoJson(#[from] transport::proto_json::ProtoJsonError),
    #[error("host settings exceed size limit")]
    TooLarge,
    #[error("host settings policy error: {0}")]
    Policy(#[from] McpHostServiceError),
}

pub fn load_host_settings(path: &Path) -> Result<HostPolicy, HostSettingsError> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(HostPolicy::default())
        }
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(32 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 32 * 1024 {
        return Err(HostSettingsError::TooLarge);
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes)?;
    if !value
        .get("enabled")
        .is_some_and(serde_json::Value::is_boolean)
    {
        return Err(HostSettingsError::Policy(McpHostServiceError::InvalidInput));
    }
    let message: wire::HostSettings =
        transport::proto_json::from_value("meow.mcp.v1.HostSettings", value)?;
    Ok(mcp_management::policy(message))
}

pub fn persist_host_settings(path: &Path, policy: &HostPolicy) -> Result<(), HostSettingsError> {
    let parent = path.parent().ok_or(HostSettingsError::MissingParent)?;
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
        .map_err(|error| HostSettingsError::Io(error.error))?;
    Ok(())
}
