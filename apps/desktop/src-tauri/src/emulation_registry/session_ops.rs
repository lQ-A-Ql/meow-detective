//! Session operations: launch, host-side edits and release.
//!
//! All long mutating operations are serialized per session through the
//! entry's `op_lock`. The global `entries` lock is only taken briefly (to
//! clone the Arc or to update status) and is never held while acquiring the
//! op-lock, so there is no lock cycle. Once the op guard is held, no other
//! operation can flip the session state, which is why the state is
//! re-verified after the guard is acquired rather than trusted from before.
//!
//! Workspace retention policy: the overlay, generated VM materials and the
//! maintenance ISO are single-session disposable artifacts. A release that
//! reaches `Released` therefore removes the session workspace best-effort.
//! A release that fails leaves the session in `FailedCleanupPending` with
//! the workspace intact so a retry can attempt the full stop/flush/unmount
//! sequence again and the artifacts remain available for inspection.

use std::sync::{Arc, Mutex};

use domain::DataSourceId;
use evidence_emulation::CowDisk;

use super::stack::{isolated_worker_thread, run_on_large_stack};
use super::vmware::{self, VmwareControl};
use super::{
    refresh_backend, BypassCaseRef, EmulationGuestPhase, EmulationRegistry, EmulationRegistryError,
    EmulationSessionStatus, EmulationState,
};
use crate::emulation_backend::EmulationBackendHandle;

/// A session resolved for a host-side edit: disk, data source and op-lock.
/// Fields are visible to sibling operation modules (`linux_bypass_ops`).
pub(super) struct EditSession {
    pub(super) disk: Arc<CowDisk>,
    pub(super) data_source_id: String,
    pub(super) op_lock: Arc<Mutex<()>>,
}

impl EmulationRegistry {
    pub fn launch(
        &self,
        session_id: &str,
    ) -> Result<EmulationSessionStatus, EmulationRegistryError> {
        let (op_lock, vmx_path, disks) = {
            let mut entries = self.entries.lock().map_err(|_| Self::lock_error())?;
            let entry = entries
                .get_mut(session_id)
                .ok_or_else(|| EmulationRegistryError::NotFound(session_id.to_string()))?;
            for disk in entry
                .disk
                .iter()
                .chain(entry.media.iter().map(|medium| &medium.disk))
            {
                Self::require_usable_disk(disk)?;
            }
            if let Some(scope) = &entry.source_scope {
                scope
                    .validate()
                    .map_err(app_services::mount_service::MountServiceError::from)?;
            }
            refresh_backend(entry);
            if entry.status.state != EmulationState::DescriptorReady {
                return Err(EmulationRegistryError::Vmware(
                    "session is not ready for launch".to_string(),
                ));
            }
            (
                Arc::clone(&entry.op_lock),
                entry.workspace.vmx_path().to_path_buf(),
                if entry.media.is_empty() {
                    entry.disk.iter().cloned().collect::<Vec<_>>()
                } else {
                    entry
                        .media
                        .iter()
                        .map(|medium| medium.disk.clone())
                        .collect()
                },
            )
        };
        let _op_guard = op_lock.lock().map_err(|_| Self::lock_error())?;
        self.require_state(session_id, EmulationState::DescriptorReady)?;
        for disk in disks {
            disk.flush()?;
        }
        let control = vmware::launch(&vmx_path)
            .map_err(|error| EmulationRegistryError::Vmware(error.to_string()))?;
        // The op guard is still held, so no release or edit could have
        // interleaved with the launch.
        let mut entries = self.entries.lock().map_err(|_| Self::lock_error())?;
        let entry = entries
            .get_mut(session_id)
            .ok_or_else(|| EmulationRegistryError::NotFound(session_id.to_string()))?;
        entry.vmware = Some(control);
        entry.status.state = EmulationState::Running;
        entry.status.guest_phase = EmulationGuestPhase::Booting;
        entry.boot_started_at = Some(std::time::Instant::now());
        Ok(entry.status.clone())
    }

    pub fn apply_bypass(
        &self,
        case: &BypassCaseRef<'_>,
        session_id: &str,
        partition_index: u32,
        rid: u32,
        action: transport::dto::EmulationBypassActionDto,
    ) -> Result<transport::dto::EmulationBypassResultDto, EmulationRegistryError> {
        let session = self.edit_session_entry(
            session_id,
            "bypass edits are only allowed before the guest is launched",
        )?;
        let _op_guard = session.op_lock.lock().map_err(|_| Self::lock_error())?;
        self.require_state(session_id, EmulationState::DescriptorReady)?;
        let mut result = app_services::emulation_bypass::apply_bypass(
            &session.disk,
            &app_services::emulation_bypass::BypassCaseContext {
                case_conn: case.case_conn,
                case_root: case.case_root,
                case_id: case.case_id,
                data_source_id: &DataSourceId(session.data_source_id),
            },
            partition_index,
            rid,
            action,
        )?;
        result.session_id = session_id.to_string();
        Ok(result)
    }

    pub fn cleanup_osdata(
        &self,
        case: &BypassCaseRef<'_>,
        session_id: &str,
        partition_index: u32,
    ) -> Result<transport::dto::EmulationOsdataCleanupDto, EmulationRegistryError> {
        let session = self.edit_session_entry(
            session_id,
            "namespace edits are only allowed before the guest is launched",
        )?;
        let _op_guard = session.op_lock.lock().map_err(|_| Self::lock_error())?;
        self.require_state(session_id, EmulationState::DescriptorReady)?;
        let mut result = app_services::emulation_osdata::cleanup_osdata(
            &session.disk,
            &app_services::emulation_bypass::BypassCaseContext {
                case_conn: case.case_conn,
                case_root: case.case_root,
                case_id: case.case_id,
                data_source_id: &DataSourceId(session.data_source_id),
            },
            partition_index,
        )?;
        result.session_id = session_id.to_string();
        Ok(result)
    }

    /// Install the UEFI fallback boot path (`\EFI\BOOT\BOOTX64.EFI`) into the
    /// session overlay. Pure disk edit: no case database access is needed.
    pub fn install_efi_fallback(
        &self,
        session_id: &str,
    ) -> Result<transport::dto::EmulationEfiFallbackResultDto, EmulationRegistryError> {
        let session = self.edit_session_entry(
            session_id,
            "ESP edits are only allowed before the guest is launched",
        )?;
        let _op_guard = session.op_lock.lock().map_err(|_| Self::lock_error())?;
        self.require_state(session_id, EmulationState::DescriptorReady)?;
        let disk = {
            let entries = self.entries.lock().map_err(|_| Self::lock_error())?;
            let entry = entries
                .get(session_id)
                .ok_or_else(|| EmulationRegistryError::NotFound(session_id.into()))?;
            entry
                .media_plan
                .as_ref()
                .and_then(|plan| plan.boot_data_source_id.as_ref())
                .and_then(|id| entry.media.iter().find(|medium| &medium.source_id == id))
                .map_or_else(|| session.disk.clone(), |medium| medium.disk.clone())
        };
        let mut result = app_services::emulation_efi_fallback::install_efi_fallback(
            &disk,
            &session.data_source_id,
        )?;
        result.session_id = session_id.to_string();
        Ok(result)
    }

    /// Assess and repair dirty Linux filesystem journals through the session overlay. Needs
    /// the case context because the volume layout comes from the source
    /// catalog.
    pub fn repair_fs_journals(
        &self,
        case: &BypassCaseRef<'_>,
        session_id: &str,
    ) -> Result<transport::dto::EmulationFsRepairResultDto, EmulationRegistryError> {
        let session = self.edit_session_entry(
            session_id,
            "filesystem repairs are only allowed before the guest is launched",
        )?;
        let _op_guard = session.op_lock.lock().map_err(|_| Self::lock_error())?;
        self.require_state(session_id, EmulationState::DescriptorReady)?;
        let mut result = app_services::emulation_fs_repair::repair_linux_fs_journals(
            &session.disk,
            &app_services::emulation_bypass::BypassCaseContext {
                case_conn: case.case_conn,
                case_root: case.case_root,
                case_id: case.case_id,
                data_source_id: &DataSourceId(session.data_source_id),
            },
        )?;
        result.session_id = session_id.to_string();
        Ok(result)
    }

    /// Resolve a session in `DescriptorReady` for a host-side edit.
    pub(super) fn edit_session_entry(
        &self,
        session_id: &str,
        state_error: &str,
    ) -> Result<EditSession, EmulationRegistryError> {
        let mut entries = self.entries.lock().map_err(|_| Self::lock_error())?;
        let entry = entries
            .get_mut(session_id)
            .ok_or_else(|| EmulationRegistryError::NotFound(session_id.to_string()))?;
        refresh_backend(entry);
        if entry.status.state != EmulationState::DescriptorReady {
            return Err(EmulationRegistryError::Vmware(state_error.to_string()));
        }
        Ok(EditSession {
            disk: entry
                .disk
                .clone()
                .ok_or_else(|| EmulationRegistryError::NotFound(session_id.into()))?,
            data_source_id: entry.status.data_source_id.clone(),
            op_lock: Arc::clone(&entry.op_lock),
        })
    }

    pub(super) fn require_state(
        &self,
        session_id: &str,
        expected: EmulationState,
    ) -> Result<(), EmulationRegistryError> {
        let mut entries = self.entries.lock().map_err(|_| Self::lock_error())?;
        let entry = entries
            .get_mut(session_id)
            .ok_or_else(|| EmulationRegistryError::NotFound(session_id.to_string()))?;
        refresh_backend(entry);
        if entry.status.state != expected {
            return Err(EmulationRegistryError::Vmware(format!(
                "session is no longer in the {expected:?} state"
            )));
        }
        if expected == EmulationState::DescriptorReady {
            if let Some(scope) = &entry.source_scope {
                scope
                    .validate()
                    .map_err(app_services::mount_service::MountServiceError::from)?;
            }
            for disk in entry
                .disk
                .iter()
                .chain(entry.media.iter().map(|medium| &medium.disk))
            {
                Self::require_usable_disk(disk)?;
            }
        }
        Ok(())
    }

    fn require_usable_disk(disk: &CowDisk) -> Result<(), EmulationRegistryError> {
        if disk.is_poisoned() {
            return Err(EmulationRegistryError::Disk(
                evidence_emulation::EmulationError::CorruptOverlay(
                    "overlay session must be released and recreated after a failed write"
                        .to_string(),
                ),
            ));
        }
        Ok(())
    }

    pub fn release(
        &self,
        session_id: &str,
    ) -> Result<EmulationSessionStatus, EmulationRegistryError> {
        if !isolated_worker_thread() {
            let registry = self.clone();
            let session_id = session_id.to_owned();
            return run_on_large_stack("release", move || registry.release_inner(&session_id));
        }
        self.release_inner(session_id)
    }

    fn release_inner(
        &self,
        session_id: &str,
    ) -> Result<EmulationSessionStatus, EmulationRegistryError> {
        let op_lock = {
            let mut entries = self.entries.lock().map_err(|_| Self::lock_error())?;
            let entry = entries
                .get_mut(session_id)
                .ok_or_else(|| EmulationRegistryError::NotFound(session_id.to_string()))?;
            if entry.status.state == EmulationState::Released {
                return Ok(entry.status.clone());
            }
            Arc::clone(&entry.op_lock)
        };
        let _op_guard = op_lock.lock().map_err(|_| Self::lock_error())?;
        // Take the resources and mark Quiescing while holding the op guard;
        // launch and host-side edits are serialized behind the same guard.
        let (vmware, disk, backend, mut media) = {
            let mut entries = self.entries.lock().map_err(|_| Self::lock_error())?;
            let entry = entries
                .get_mut(session_id)
                .ok_or_else(|| EmulationRegistryError::NotFound(session_id.to_string()))?;
            if entry.status.state == EmulationState::Released {
                return Ok(entry.status.clone());
            }
            entry.status.state = EmulationState::Quiescing;
            entry.status.guest_phase = EmulationGuestPhase::Unknown;
            entry.boot_started_at = None;
            (
                entry.vmware.take(),
                entry
                    .disk
                    .clone()
                    .ok_or_else(|| EmulationRegistryError::NotFound(session_id.into()))?,
                entry.backend.take(),
                std::mem::take(&mut entry.media),
            )
        };
        // The long stop/flush/unmount sequence runs without the global lock.
        let outcome = quiesce_resources(vmware.as_ref(), &disk, backend.as_ref()).and_then(|()| {
            for medium in &mut media {
                if let Some(backend) = &medium.backend {
                    backend
                        .stop()
                        .map_err(|error| EmulationRegistryError::Backend(error.to_string()))?;
                }
                medium.backend.take();
            }
            Ok(())
        });
        let mut entries = self.entries.lock().map_err(|_| Self::lock_error())?;
        let entry = entries
            .get_mut(session_id)
            .ok_or_else(|| EmulationRegistryError::NotFound(session_id.to_string()))?;
        match outcome {
            Ok(()) => {
                entry.status.state = EmulationState::Released;
                entry.status.error = None;
                let status = entry.status.clone();
                entry.disk.take();
                entry.source_scope.take();
                drop(disk);
                drop(media);
                drop(backend);
                // The overlay and materials are single-session disposable
                // artifacts; the backend is stopped, so drop the workspace.
                entry.workspace.remove_best_effort();
                Ok(status)
            }
            Err(error) => {
                entry.media = media;
                // Put the handles back so a retry attempts the full sequence
                // again; both stop paths are idempotent.
                if entry.vmware.is_none() {
                    entry.vmware = vmware;
                }
                if entry.backend.is_none() {
                    entry.backend = backend;
                }
                entry.status.state = EmulationState::FailedCleanupPending;
                entry.status.error = Some(error.to_string());
                Err(error)
            }
        }
    }
}

fn quiesce_resources(
    vmware: Option<&VmwareControl>,
    disk: &Arc<CowDisk>,
    backend: Option<&EmulationBackendHandle>,
) -> Result<(), EmulationRegistryError> {
    if let Some(control) = vmware {
        control
            .stop_bounded()
            .map_err(|error| EmulationRegistryError::Vmware(error.to_string()))?;
    }
    if let Err(error) = disk.flush() {
        // A poisoned overlay cannot flush by design; the workspace is
        // disposable either way, so do not trap the session in
        // FailedCleanupPending over an unwinnable retry.
        if disk.is_poisoned() {
            tracing::warn!(error = %error, "release: overlay is poisoned, skipping flush");
        } else {
            return Err(error.into());
        }
    }
    if let Some(backend) = backend {
        backend
            .stop()
            .map_err(|error| EmulationRegistryError::Backend(error.to_string()))?;
    }
    Ok(())
}
