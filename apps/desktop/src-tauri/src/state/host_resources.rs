use std::{path::PathBuf, sync::Arc};

use super::AppState;

impl From<&AppState> for crate::mcp_host::HostContext {
    fn from(state: &AppState) -> Self {
        Self {
            cases: state.case_session_reader(),
            host: state.mcp_host.clone(),
            tasks: state.into(),
            events: state.app_handle.clone(),
        }
    }
}

impl From<AppState> for crate::mcp_host::HostContext {
    fn from(state: AppState) -> Self {
        Self::from(&state)
    }
}

impl AppState {
    pub(crate) fn config_dir() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Meow_Detective")
    }
    pub(crate) fn app_update(&self) -> &Arc<crate::app_update::UpdateRuntime> {
        &self.app_update
    }

    pub(crate) fn mcp_host(&self) -> &Arc<crate::mcp_host::McpHostRuntime> {
        &self.mcp_host
    }

    pub(crate) fn app_settings_path(&self) -> &PathBuf {
        &self.app_settings_path
    }

    pub(crate) fn mount_registry(&self) -> &Arc<crate::mount_registry::MountRegistry> {
        &self.mount_registry
    }

    pub(crate) fn physical_mount_registry(
        &self,
    ) -> &Arc<crate::physical_mount_registry::PhysicalMountRegistry> {
        &self.physical_mount_registry
    }

    pub(crate) fn emulation_registry(&self) -> &Arc<crate::emulation_registry::EmulationRegistry> {
        &self.emulation_registry
    }
}
