use std::sync::{LazyLock, Mutex};

use super::{host::host_memory_snapshot, GLOBAL_BYTES, MIB};

// Reserve 2 GiB of tolerance for hardware-reserved memory on 32 GiB hosts.
const WORKSTATION_MIN_PHYSICAL_GIB: u64 = 30;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResourceProfile {
    #[default]
    Standard,
    Workstation,
}

impl ResourceProfile {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Workstation => "workstation",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessResourcePolicy {
    pub profile: ResourceProfile,
    pub root_bytes: u64,
    /// Observed resident target, not an operating-system hard limit.
    pub resident_target_bytes: u64,
}

impl ProcessResourcePolicy {
    /// Keep retained metadata from consuming the larger Workstation pool.
    /// Standard retains its existing capacity and Workstation shares that cap.
    pub fn metadata_limit_bytes(self) -> u64 {
        self.root_bytes.min(GLOBAL_BYTES)
    }
}

#[derive(Debug, Clone, Copy, thiserror::Error)]
pub enum ProfileError {
    #[error("resource profile already captured as {active:?}; restart to select {requested:?}")]
    AlreadyConfigured {
        active: ResourceProfile,
        requested: ResourceProfile,
    },
    #[error(
        "workstation requires Windows with at least {minimum} GiB of system-visible physical memory",
        minimum = WORKSTATION_MIN_PHYSICAL_GIB
    )]
    UnsupportedHost,
}

#[derive(Default)]
pub(super) struct ProfileSelection(Option<ProcessResourcePolicy>);

impl ProfileSelection {
    pub(super) fn select(
        &mut self,
        profile: ResourceProfile,
        workstation_host: bool,
    ) -> Result<ProcessResourcePolicy, ProfileError> {
        if let Some(active) = self.0 {
            return if active.profile == profile {
                Ok(active)
            } else {
                Err(ProfileError::AlreadyConfigured {
                    active: active.profile,
                    requested: profile,
                })
            };
        }
        if profile == ResourceProfile::Workstation && !workstation_host {
            return Err(ProfileError::UnsupportedHost);
        }
        let policy = ProcessResourcePolicy {
            profile,
            root_bytes: match profile {
                ResourceProfile::Standard => GLOBAL_BYTES,
                ResourceProfile::Workstation => 6144 * MIB,
            },
            resident_target_bytes: match profile {
                ResourceProfile::Standard => 2048 * MIB,
                ResourceProfile::Workstation => 6144 * MIB,
            },
        };
        self.0 = Some(policy);
        Ok(policy)
    }
}

static SELECTION: LazyLock<Mutex<ProfileSelection>> = LazyLock::new(Mutex::default);

/// Capture one profile for the entire process, before creating any resource owner.
/// Even an idle process must restart to change an already captured profile.
pub fn configure_process_profile(
    profile: ResourceProfile,
) -> Result<ProcessResourcePolicy, ProfileError> {
    let supported = profile == ResourceProfile::Standard || workstation_host();
    SELECTION
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .select(profile, supported)
}

pub fn process_resource_policy() -> ProcessResourcePolicy {
    let mut selection = SELECTION.lock().unwrap_or_else(|p| p.into_inner());
    selection.0.unwrap_or_else(|| {
        let profile = default_resource_profile();
        selection
            .select(profile, profile == ResourceProfile::Workstation)
            .expect("host default profile is supported")
    })
}

pub fn default_resource_profile() -> ResourceProfile {
    if workstation_host() {
        ResourceProfile::Workstation
    } else {
        ResourceProfile::Standard
    }
}

#[cfg(test)]
#[path = "../../tests/unit/resource_profile.rs"]
mod tests;

/// Validate a next-start request without changing this process's captured policy.
pub fn validate_process_profile(profile: ResourceProfile) -> Result<(), ProfileError> {
    if profile == ResourceProfile::Workstation && !workstation_host() {
        Err(ProfileError::UnsupportedHost)
    } else {
        Ok(())
    }
}

fn workstation_host() -> bool {
    cfg!(target_os = "windows")
        && meets_workstation_memory_minimum(host_memory_snapshot().total_physical_bytes)
}

fn meets_workstation_memory_minimum(total_physical_bytes: Option<u64>) -> bool {
    total_physical_bytes.is_some_and(|n| n >= WORKSTATION_MIN_PHYSICAL_GIB * 1024 * MIB)
}

/// Inspect an already captured profile without selecting the host default.
pub fn configured_process_resource_policy() -> Option<ProcessResourcePolicy> {
    SELECTION.lock().unwrap_or_else(|p| p.into_inner()).0
}
