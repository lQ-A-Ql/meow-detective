//! One process resource runtime, activated before services touch the default pool.
use std::path::Path;

use source_kernel::resources::{
    configure_process_profile, configured_process_resource_policy, start_resource_pressure_monitor,
    ProcessResourcePolicy, ResourcePressureMonitor,
};

use super::{load, SettingsError};

pub struct AppResourceRuntime {
    _pressure: ResourcePressureMonitor,
}

impl AppResourceRuntime {
    pub fn start(settings_path: &Path) -> Result<Self, SettingsError> {
        let requested = load(settings_path)?.resource_profile;
        configure_process_profile(requested)?;
        Ok(Self {
            _pressure: start_resource_pressure_monitor()?,
        })
    }
}

/// Inspection must not capture standard before requested settings are loaded.
pub fn active_resource_policy() -> Option<ProcessResourcePolicy> {
    configured_process_resource_policy()
}
