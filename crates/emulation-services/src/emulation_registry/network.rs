use std::path::Path;
use std::sync::Arc;

use crate::emulation_bypass::BypassCaseContext;
use domain::{CaseId, DataSourceId};
use evidence_emulation::{CowDisk, VmNetworkMode, VmOptions};

use super::EmulationRegistryError;

pub(super) fn cleanup_prepare_failure(
    workspace: &super::workspace::SessionWorkspace,
    backend: &crate::emulation_backend::EmulationBackendHandle,
    error: EmulationRegistryError,
) -> EmulationRegistryError {
    let _ = backend.stop();
    workspace.remove_best_effort();
    error
}

pub(super) fn build_maintenance_for_guest(
    requested: bool,
    linux: bool,
    derived_ntfs: bool,
    preflight: &domain::emulation::EmulationPreflight,
    maintenance_tool: fn() -> Option<std::path::PathBuf>,
) -> Result<Option<super::materials::MaintenancePayload>, EmulationRegistryError> {
    if !requested || linux {
        return Ok(None);
    }
    super::materials::build_maintenance_payload(preflight, derived_ntfs, maintenance_tool)
}

pub(super) fn prepare_linux_network_if_needed(
    is_linux: bool,
    options: VmOptions,
    disk: &Arc<CowDisk>,
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
) -> Result<(), EmulationRegistryError> {
    if is_linux && options.network_mode != VmNetworkMode::Off {
        crate::emulation_linux_bypass::prepare_network_for_emulation(
            disk,
            &BypassCaseContext {
                case_conn: case_conn.read(),
                case_root,
                case_id,
                data_source_id,
            },
        )?;
    }
    Ok(())
}
