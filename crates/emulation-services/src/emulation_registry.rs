use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::emulation_plan::EmulationPlanError;
use crate::BlockDeviceError;
use domain::{CaseId, DataSourceId};
use evidence_emulation::{CowDisk, CowDiskConfig, EmulationError, VmOptions, VmwareFirmware};
use thiserror::Error;

use crate::emulation_backend::{self, EmulationBackendHandle};

mod admission;
mod backend_status;
mod guest;
mod guest_phase;
mod linux_bypass_ops;
mod materials;
mod media;
mod media_materials;
mod network;
mod prepare;
mod query;
mod recovery_media;
mod session_discovery;
mod session_ops;
mod shutdown;
mod stack;
mod vmware;
mod workspace;

use backend_status::refresh_backend;
use guest_phase::refresh_guest_phase;
pub use materials::maintenance_tool_available;
use materials::{detect_firmware, prepare_machine_materials};
use network::{
    build_maintenance_for_guest, cleanup_prepare_failure, prepare_linux_network_if_needed,
};
use recovery_media::RecoveryMedia;
use vmware::VmwareControl;
use workspace::{ProvenanceIds, SessionWorkspace};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmulationState {
    DescriptorReady,
    Running,
    Quiescing,
    Released,
    FailedCleanupPending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmulationGuestPhase {
    Unknown,
    Booting,
    FilesystemMounted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulationSessionStatus {
    pub session_id: String,
    pub data_source_id: String,
    pub state: EmulationState,
    pub guest_phase: EmulationGuestPhase,
    pub logical_length: u64,
    pub maintenance_media: bool,
    pub error: Option<String>,
}

#[derive(Debug, Error)]
pub enum EmulationRegistryError {
    #[error("emulation registry lock is poisoned")]
    LockPoisoned,
    #[error("emulation session {0} was not found")]
    NotFound(String),
    #[error("the data source already has an active emulation session ({session_id})")]
    AlreadyActive { session_id: String },
    #[error("emulation source validation failed: {0}")]
    Source(#[from] EmulationPlanError),
    #[error("emulation block provider failed: {0}")]
    Block(#[from] BlockDeviceError),
    #[error("emulation disk failed: {0}")]
    Disk(#[from] EmulationError),
    #[error("emulation workspace failed: {0}")]
    Workspace(String),
    #[error("emulation mount backend failed: {0}")]
    Backend(String),
    #[error("VMware Workstation control failed: {0}")]
    Vmware(String),
    #[error("WinPE recovery media validation failed: {0}")]
    RecoveryMedia(String),
    #[error("emulation bypass failed: {0}")]
    Bypass(#[from] crate::emulation_bypass::EmulationBypassError),
}

impl domain::error::ServiceErrorCategory for EmulationRegistryError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::LockPoisoned => domain::error::ErrorCategory::Internal,
            Self::NotFound(_) | Self::AlreadyActive { .. } => {
                domain::error::ErrorCategory::Validation
            }
            Self::Source(error) => error.category(),
            Self::Block(_) | Self::Disk(_) | Self::Workspace(_) => domain::error::ErrorCategory::Io,
            Self::RecoveryMedia(_) => domain::error::ErrorCategory::Validation,
            Self::Backend(_) | Self::Vmware(_) => domain::error::ErrorCategory::External,
            Self::Bypass(error) => error.category(),
        }
    }
}

#[derive(Clone)]
pub struct EmulationRegistry {
    entries: Arc<Mutex<HashMap<String, EmulationEntry>>>,
    maintenance_tool: fn() -> Option<std::path::PathBuf>,
}

/// Case-scoped references the registry needs to build the service context
/// after resolving the session's data source.
pub struct BypassCaseRef<'a> {
    pub case_conn: persistence_sqlite::CaseReadView<'a>,
    pub case_root: &'a Path,
    pub case_id: &'a CaseId,
}

struct EmulationEntry {
    case_id: String,
    status: EmulationSessionStatus,
    workspace: SessionWorkspace,
    disk: Option<Arc<CowDisk>>,
    media: Vec<media::SessionMedia>,
    media_plan: Option<domain::emulation::EmulationMediaPlan>,
    source_resources: Option<crate::emulation_plan::PreparedEmulationResources>,
    dependencies: Vec<domain::structure::SourceRevisionRef>,
    backend: Option<EmulationBackendHandle>,
    vmware: Option<VmwareControl>,
    boot_started_at: Option<Instant>,
    /// Serializes the long mutating operations (launch, host-side edits,
    /// release) of this session. The global `entries` lock is only ever
    /// taken briefly — to clone this Arc or to update status — and never
    /// held while acquiring this lock, so there is no lock cycle.
    op_lock: Arc<Mutex<()>>,
}

impl EmulationRegistry {
    pub fn new(maintenance_tool: fn() -> Option<std::path::PathBuf>) -> Self {
        Self {
            entries: Arc::new(Mutex::new(HashMap::new())),
            maintenance_tool,
        }
    }

    fn lock_error() -> EmulationRegistryError {
        EmulationRegistryError::LockPoisoned
    }
}

impl Default for EmulationRegistry {
    fn default() -> Self {
        Self::new(|| None)
    }
}
#[cfg(test)]
#[path = "../tests/unit/emulation_registry.rs"]
mod tests;
