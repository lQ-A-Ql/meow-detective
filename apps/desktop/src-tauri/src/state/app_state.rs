use app_services::bitlocker_service::BitLockerKeyStore;
use app_services::bitlocker_service::BitLockerUnlockRegistry;
use app_services::cases::ActiveCase;
use app_services::evidence::EvidenceLineageService;
use app_services::import::StructureRunCapabilityPort;
use app_services::import::StructureRunControlService;
use app_services::import::StructureRunQueryService;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::AppHandle;
use tokio::sync::RwLock;
use transport::CommandError;

use super::bitlocker_dictionary::BitLockerDictionaryAttackRegistry;
use super::hex_search::HexSearchJobRegistry;
use super::task_manager::TaskManager;
#[cfg(feature = "emulation")]
use crate::emulation_registry::EmulationRegistry;
use app_services::evidence::PreviewRuntimeRegistry;
#[cfg(feature = "mount")]
use app_services::evidence::{MountRegistry, PhysicalMountRegistry};

/// Application state shared across Tauri commands.
#[derive(Clone)]
pub struct AppState {
    pub(super) app_handle: Arc<OnceLock<AppHandle>>,
    pub(super) app_update: Arc<crate::app_update::UpdateRuntime>,
    /// Currently active case (if any).
    pub(super) active_case: Arc<Mutex<Option<Arc<ActiveCase>>>>,
    /// Bounded read-only pool for case metadata queries and previews.
    pub(super) read_pool: super::case_database::SharedCaseReadPool,
    /// Serializes create/open/close/delete transitions across the active case.
    pub(super) case_lifecycle: Arc<RwLock<()>>,
    pub(super) case_transition_owner: Arc<tokio::sync::Mutex<()>>,
    /// Manager for background tasks.
    pub(super) task_manager: Arc<TaskManager>,
    /// Shared per-case projection coalescing state.
    pub(super) case_projection_requests: Arc<app_services::cases::CaseProjectionRequests>,
    /// Shared single-flight tracker for manual timeline rebuilds.
    pub(super) timeline_rebuilds: Arc<app_services::import::TimelineRebuildTracker>,
    /// Embedded loopback MCP listener and persisted tool policy.
    #[cfg(feature = "mcp")]
    pub(super) mcp_host: Arc<crate::mcp_host::McpHostRuntime>,
    /// Application settings file path
    pub(super) app_settings_path: PathBuf,
    /// Source-scoped evidence runtimes and opaque preview sessions.
    pub(super) preview_runtime: Arc<PreviewRuntimeRegistry>,
    pub(super) registry_browser: Arc<app_services::analysis::RegistryBrowserRegistry>,
    /// Session-scoped structure run queries and opaque pagination cursors.
    pub(super) structure_run_queries: Arc<StructureRunQueryService>,
    pub(super) structure_run_controls: Arc<StructureRunControlService>,
    pub(super) structure_run_capabilities: Arc<StructureRunCapabilityPort>,
    pub(super) evidence_lineage: Arc<EvidenceLineageService>,
    /// Verified BitLocker cipher state. Credentials are never stored here.
    pub(super) bitlocker_runtime: Arc<BitLockerUnlockRegistry>,
    /// OS-protected persistence for verified FVEK/tweak packages.
    pub(super) bitlocker_key_store: Arc<dyn BitLockerKeyStore>,
    /// In-memory progress and terminal state for BitLocker dictionary jobs.
    pub(super) bitlocker_dictionary_attacks: Arc<BitLockerDictionaryAttackRegistry>,
    /// In-memory progress and terminal state for whole-file hex searches.
    pub(super) hex_search_jobs: Arc<HexSearchJobRegistry>,
    /// Active user-mode read-only logical mounts.
    #[cfg(feature = "mount")]
    pub(super) mount_registry: Arc<MountRegistry>,
    /// Active loopback iSCSI read-only physical-disk mounts.
    #[cfg(feature = "mount")]
    pub(super) physical_mount_registry: Arc<PhysicalMountRegistry>,
    /// Active application-owned copy-on-write emulation sessions.
    #[cfg(feature = "emulation")]
    pub(super) emulation_registry: Arc<EmulationRegistry>,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new(Self::config_dir())
    }
}

impl AppState {
    pub(crate) fn new(config_dir: PathBuf) -> Self {
        let app_settings_path = config_dir.join("app-settings.json");
        let task_manager = Arc::new(TaskManager::new());
        let preview_runtime = Arc::new(PreviewRuntimeRegistry::default());
        let bitlocker_runtime = Arc::new(BitLockerUnlockRegistry::default());
        let structure_run_capabilities = Arc::new(StructureRunCapabilityPort::with_bitlocker(
            Arc::clone(&preview_runtime),
            Arc::clone(&bitlocker_runtime),
        ));

        Self {
            app_handle: Arc::new(OnceLock::new()),
            app_update: Arc::new(crate::app_update::UpdateRuntime::default()),
            active_case: Arc::new(Mutex::new(None)),
            read_pool: Arc::new(Mutex::new(None)),
            case_lifecycle: Arc::new(RwLock::new(())),
            case_transition_owner: Arc::new(tokio::sync::Mutex::new(())),
            task_manager: Arc::clone(&task_manager),
            case_projection_requests: Arc::new(
                app_services::cases::CaseProjectionRequests::default(),
            ),
            timeline_rebuilds: Arc::new(app_services::import::TimelineRebuildTracker::default()),
            #[cfg(feature = "mcp")]
            mcp_host: Arc::new(crate::mcp_host::McpHostRuntime::new(
                config_dir.join("mcp-host.json"),
            )),
            app_settings_path,
            preview_runtime,
            registry_browser: Arc::new(app_services::analysis::RegistryBrowserRegistry::default()),
            structure_run_queries: Arc::new(StructureRunQueryService::new()),
            structure_run_controls: Arc::new(StructureRunControlService::new(
                task_manager,
                structure_run_capabilities.clone(),
            )),
            structure_run_capabilities,
            evidence_lineage: Arc::new(EvidenceLineageService::new()),
            bitlocker_runtime,
            bitlocker_key_store: crate::bitlocker_key_store::platform_bitlocker_key_store(),
            bitlocker_dictionary_attacks: Arc::new(BitLockerDictionaryAttackRegistry::default()),
            hex_search_jobs: Arc::new(HexSearchJobRegistry::default()),
            #[cfg(feature = "mount")]
            mount_registry: Arc::new(MountRegistry::default()),
            #[cfg(feature = "mount")]
            physical_mount_registry: Arc::new(PhysicalMountRegistry::default()),
            #[cfg(feature = "emulation")]
            emulation_registry: Arc::new(EmulationRegistry::new(crate::embedded_maintenance::path)),
        }
    }
    pub fn set_app_handle(&self, app: AppHandle) -> Result<(), String> {
        self.app_handle
            .set(app)
            .map_err(|_| "application handle is already initialized".to_string())
    }

    pub fn app_handle(&self) -> Option<AppHandle> {
        self.app_handle.get().cloned()
    }

    pub fn retire_preview_case(
        &self,
        case_id: &str,
        timeout: Duration,
    ) -> Result<bool, CommandError> {
        #[cfg(feature = "emulation")]
        emulation_services::emulation_plan::clear_emulation_preflight_cache();
        self.registry_browser
            .invalidate_case(case_id)
            .map_err(CommandError::from_typed_service_error)?;
        let drained = self
            .preview_runtime
            .retire_case_and_drain(case_id, timeout)
            .map_err(CommandError::from_typed_service_error)?;
        if drained {
            self.bitlocker_runtime
                .invalidate_case(case_id)
                .map_err(|error| CommandError::internal(error.to_string()))?;
        }
        Ok(drained)
    }

    #[cfg(any(feature = "mount", feature = "emulation"))]
    pub fn cleanup_mounts_for_case(&self, case_id: &str) -> Result<(), CommandError> {
        // Run every cleanup even when an earlier driver failed to detach.
        [
            #[cfg(feature = "mount")]
            self.mount_registry
                .cleanup_case(case_id)
                .map_err(CommandError::from_typed_service_error),
            #[cfg(feature = "mount")]
            self.physical_mount_registry
                .cleanup_case(case_id)
                .map_err(CommandError::from_typed_service_error),
            #[cfg(feature = "emulation")]
            self.emulation_registry
                .cleanup_case(case_id)
                .map_err(CommandError::from_typed_service_error),
        ]
        .into_iter()
        .collect()
    }

    #[cfg(any(feature = "mount", feature = "emulation"))]
    pub fn cleanup_mounts_for_source(
        &self,
        case_id: &str,
        data_source_id: &str,
    ) -> Result<(), CommandError> {
        [
            #[cfg(feature = "mount")]
            self.mount_registry
                .cleanup_source(case_id, data_source_id)
                .map_err(CommandError::from_typed_service_error),
            #[cfg(feature = "mount")]
            self.physical_mount_registry
                .cleanup_source(case_id, data_source_id)
                .map_err(CommandError::from_typed_service_error),
            #[cfg(feature = "emulation")]
            self.emulation_registry
                .cleanup_source(case_id, data_source_id)
                .map_err(CommandError::from_typed_service_error),
        ]
        .into_iter()
        .collect()
    }

    pub fn retire_preview_source(
        &self,
        case_id: &str,
        data_source_id: &str,
        timeout: Duration,
    ) -> Result<bool, CommandError> {
        self.registry_browser
            .invalidate_source(case_id, data_source_id)
            .map_err(CommandError::from_typed_service_error)?;
        let drained = self
            .preview_runtime
            .retire_source_and_drain(case_id, data_source_id, timeout)
            .map_err(CommandError::from_typed_service_error)?;
        if drained {
            self.bitlocker_runtime
                .invalidate_source(case_id, data_source_id)
                .map_err(|error| CommandError::internal(error.to_string()))?;
        }
        Ok(drained)
    }

    pub fn reactivate_preview_case(&self, case_id: &str) -> Result<(), CommandError> {
        self.preview_runtime
            .reactivate_case(case_id)
            .map_err(CommandError::from_typed_service_error)
    }

    pub fn reactivate_preview_source(
        &self,
        case_id: &str,
        data_source_id: &str,
    ) -> Result<(), CommandError> {
        self.preview_runtime
            .reactivate_source(case_id, data_source_id)
            .map_err(CommandError::from_typed_service_error)
    }
}
