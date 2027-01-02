//! One process resource runtime, activated before services touch the default pool.
use std::path::Path;

use source_kernel::resources::{
    configure_process_profile, configured_process_resource_policy,
    ensure_storage_reclaimers_registered, process_resource_policy, start_resource_pressure_monitor,
    ProcessResourcePolicy, ResourcePressureMonitor,
};

use super::{read_settings_with_profile_selection, SettingsError};

pub struct AppResourceRuntime {
    _pressure: ResourcePressureMonitor,
}

impl AppResourceRuntime {
    pub fn start(settings_path: &Path) -> Result<Self, SettingsError> {
        // Startup must not probe paths that are only needed by individual workflows.
        let (settings, explicit_profile) = read_settings_with_profile_selection(settings_path)?;
        if explicit_profile {
            configure_process_profile(settings.resource_profile)?;
        } else {
            process_resource_policy();
        }
        ensure_storage_reclaimers_registered();
        Ok(Self {
            _pressure: start_resource_pressure_monitor()?,
        })
    }
}

/// Inspection leaves profile selection to application startup.
pub fn active_resource_policy() -> Option<ProcessResourcePolicy> {
    configured_process_resource_policy()
}
