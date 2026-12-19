//! One process resource runtime, activated before services touch the default pool.
use std::path::Path;

use source_kernel::resources::{
    configure_process_profile, configured_process_resource_policy, start_resource_pressure_monitor,
    ProcessResourcePolicy, ProfileError, ResourcePressureMonitor, ResourceProfile,
};

use super::{read_settings, SettingsError};

pub struct AppResourceRuntime {
    _pressure: ResourcePressureMonitor,
}

impl AppResourceRuntime {
    pub fn start(settings_path: &Path) -> Result<Self, SettingsError> {
        // Startup must not probe paths that are only needed by individual workflows.
        let requested = read_settings(settings_path)?.resource_profile;
        activate_profile(requested, |profile| {
            configure_process_profile(profile).map(|_| ())
        })?;
        Ok(Self {
            _pressure: start_resource_pressure_monitor()?,
        })
    }
}

fn activate_profile(
    requested: ResourceProfile,
    mut configure: impl FnMut(ResourceProfile) -> Result<(), ProfileError>,
) -> Result<(), ProfileError> {
    match configure(requested) {
        Err(ProfileError::UnsupportedHost) if requested == ResourceProfile::Workstation => {
            configure(ResourceProfile::Standard)?;
            tracing::warn!(
                "Workstation is unavailable on this host; using Standard without changing settings"
            );
            Ok(())
        }
        result => result,
    }
}

/// Inspection must not capture standard before requested settings are loaded.
pub fn active_resource_policy() -> Option<ProcessResourcePolicy> {
    configured_process_resource_policy()
}

#[cfg(test)]
#[path = "../../tests/unit/settings_resource_runtime.rs"]
mod tests;
