use app_services::bitlocker_service::BitLockerKeyStore;
use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use source_kernel::active_case::ActiveCase;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use structure_runtime::evidence_lineage_service::EvidenceLineageService;
use structure_runtime::structure_run_control_service::StructureRunControlService;
use structure_runtime::structure_run_query_service::StructureRunQueryService;
use tauri::AppHandle;
use tokio::sync::RwLock;
use transport::CommandError;

use super::bitlocker_dictionary::BitLockerDictionaryAttackRegistry;
use super::hex_search::HexSearchJobRegistry;
use super::task_manager::TaskManager;
use crate::emulation_registry::EmulationRegistry;
use crate::mount_registry::MountRegistry;
use crate::physical_mount_registry::PhysicalMountRegistry;
use app_services::evidence::PreviewRuntimeRegistry;

const APP_CODE_NAME: &str = "Meow_Detective";

/// Application state shared across Tauri commands.
#[derive(Clone)]
pub struct AppState {
    pub(super) app_handle: Arc<OnceLock<AppHandle>>,
    pub(super) app_update: Arc<crate::app_update::UpdateRuntime>,
    /// Currently active case (if any).
    pub(super) active_case: Arc<Mutex<Option<ActiveCase>>>,
    /// Bounded read-only pool for case metadata queries and previews.
    pub(super) read_pool: super::case_database::SharedCaseReadPool,
    /// Serializes create/open/close/delete transitions across the active case.
    pub(super) case_lifecycle: Arc<RwLock<()>>,
    pub(super) case_transition_owner: Arc<tokio::sync::Mutex<()>>,
    /// Manager for background tasks.
    pub(super) task_manager: Arc<TaskManager>,
    /// Embedded MCP host settings file path.
    pub(super) mcp_host_settings_path: PathBuf,
    /// Embedded loopback MCP listener and persisted tool policy.
    pub(super) mcp_host: Arc<crate::mcp_host::McpHostRuntime>,
    /// Application settings file path
    pub(super) app_settings_path: PathBuf,
    /// Source-scoped evidence runtimes and opaque preview sessions.
    pub(super) preview_runtime: Arc<PreviewRuntimeRegistry>,
    pub(super) registry_browser:
        Arc<analysis_core::registry_browser_service::RegistryBrowserRegistry>,
    /// Session-scoped structure run queries and opaque pagination cursors.
    pub(super) structure_run_queries: Arc<StructureRunQueryService>,
    pub(super) structure_run_controls: Arc<StructureRunControlService>,
    pub(super) structure_run_capabilities: Arc<StructureRunCapabilityPort>,
    pub(super) evidence_lineage: Arc<EvidenceLineageService>,
    pub(super) ledger: Arc<app_services::ledger_service::LedgerService>,
    /// Verified BitLocker cipher state. Credentials are never stored here.
    pub(super) bitlocker_runtime: Arc<BitLockerUnlockRegistry>,
    /// OS-protected persistence for verified FVEK/tweak packages.
    pub(super) bitlocker_key_store: Arc<dyn BitLockerKeyStore>,
    /// In-memory progress and terminal state for BitLocker dictionary jobs.
    pub(super) bitlocker_dictionary_attacks: Arc<BitLockerDictionaryAttackRegistry>,
    /// In-memory progress and terminal state for whole-file hex searches.
    pub(super) hex_search_jobs: Arc<HexSearchJobRegistry>,
    /// Active user-mode read-only logical mounts.
    pub(super) mount_registry: Arc<MountRegistry>,
    /// Active loopback iSCSI read-only physical-disk mounts.
    pub(super) physical_mount_registry: Arc<PhysicalMountRegistry>,
    /// Active application-owned copy-on-write emulation sessions.
    pub(super) emulation_registry: Arc<EmulationRegistry>,
}

impl Default for AppState {
    fn default() -> Self {
        let config_dir = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(APP_CODE_NAME);
        Self::new(config_dir)
    }
}

impl AppState {
    pub(crate) fn new(config_dir: PathBuf) -> Self {
        let mcp_host_settings_path = config_dir.join("mcp-host.json");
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
            mcp_host_settings_path,
            mcp_host: Arc::new(crate::mcp_host::McpHostRuntime::default()),
            app_settings_path,
            preview_runtime,
            registry_browser: Arc::new(
                analysis_core::registry_browser_service::RegistryBrowserRegistry::default(),
            ),
            structure_run_queries: Arc::new(StructureRunQueryService::new()),
            structure_run_controls: Arc::new(StructureRunControlService::new(
                task_manager,
                structure_run_capabilities.clone(),
            )),
            structure_run_capabilities,
            evidence_lineage: Arc::new(EvidenceLineageService::new()),
            ledger: Arc::new(app_services::ledger_service::LedgerService::default()),
            bitlocker_runtime,
            bitlocker_key_store: crate::bitlocker_key_store::platform_bitlocker_key_store(),
            bitlocker_dictionary_attacks: Arc::new(BitLockerDictionaryAttackRegistry::default()),
            hex_search_jobs: Arc::new(HexSearchJobRegistry::default()),
            mount_registry: Arc::new(MountRegistry::default()),
            physical_mount_registry: Arc::new(PhysicalMountRegistry::default()),
            emulation_registry: Arc::new(EmulationRegistry::default()),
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
        source_reconstruction::mount_service::clear_emulation_preflight_cache();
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

    pub fn cleanup_mounts_for_case(&self, case_id: &str) -> Result<(), CommandError> {
        let logical = self
            .mount_registry
            .cleanup_case(case_id)
            .map_err(CommandError::from_typed_service_error);
        let physical = self
            .physical_mount_registry
            .cleanup_case(case_id)
            .map_err(CommandError::from_typed_service_error);
        let emulation = self
            .emulation_registry
            .cleanup_case(case_id)
            .map_err(CommandError::from_typed_service_error);
        logical.and(physical).and(emulation)
    }

    pub fn cleanup_mounts_for_source(
        &self,
        case_id: &str,
        data_source_id: &str,
    ) -> Result<(), CommandError> {
        let logical = self
            .mount_registry
            .cleanup_source(case_id, data_source_id)
            .map_err(CommandError::from_typed_service_error);
        let physical = self
            .physical_mount_registry
            .cleanup_source(case_id, data_source_id)
            .map_err(CommandError::from_typed_service_error);
        let emulation = self
            .emulation_registry
            .cleanup_source(case_id, data_source_id)
            .map_err(CommandError::from_typed_service_error);
        logical.and(physical).and(emulation)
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
