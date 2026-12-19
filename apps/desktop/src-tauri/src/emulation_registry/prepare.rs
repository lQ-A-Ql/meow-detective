//! prepare for emulation sessions.
use super::*;
use app_services::cases::CaseReadAccess;

struct SingleSessionRequest<'a> {
    case_conn: app_services::cases::CaseReadView<'a>,
    case_root: &'a Path,
    case_id: &'a CaseId,
    data_source_id: &'a DataSourceId,
    recovery_iso: Option<&'a Path>,
    options: VmOptions,
    resources: emulation_services::emulation_plan::PreparedEmulationResources,
    guest: super::guest::GuestProfile,
}

impl EmulationRegistry {
    pub fn prepare_session(
        &self,
        case_conn: &mut app_services::cases::CaseReadSession,
        case_root: &Path,
        case_id: &CaseId,
        data_source_id: &DataSourceId,
        recovery_iso: Option<&Path>,
        options: VmOptions,
    ) -> Result<EmulationSessionStatus, EmulationRegistryError> {
        self.reject_duplicate(case_root, case_id, data_source_id)?;
        let resources = emulation_services::emulation_plan::EmulationService::new(
            case_conn, case_root, case_id,
        )
        .prepare(data_source_id, recovery_iso.is_some())?;
        let facts = resources.facts();
        if facts.preflight.media_plan.is_some() {
            return self.prepare_composed(
                case_conn,
                case_root,
                case_id,
                data_source_id,
                resources,
                options,
            );
        }
        let guest = super::guest::guest_profile(facts.guest.clone());
        self.prepare_single_session(SingleSessionRequest {
            case_conn: case_conn.read(),
            case_root,
            case_id,
            data_source_id,
            recovery_iso,
            options,
            resources,
            guest,
        })
    }

    fn prepare_single_session(
        &self,
        request: SingleSessionRequest<'_>,
    ) -> Result<EmulationSessionStatus, EmulationRegistryError> {
        let SingleSessionRequest {
            case_conn,
            case_root,
            case_id,
            data_source_id,
            recovery_iso,
            options,
            resources,
            guest,
        } = request;
        if guest.is_linux && recovery_iso.is_some() {
            return Err(EmulationRegistryError::RecoveryMedia(
                "Recovery media is unavailable for Linux emulation".to_string(),
            ));
        }
        let recovery_media = open_recovery_media(recovery_iso)?;
        resources.validate()?;
        let parent = resources.single_parent()?;
        let preflight = &resources.facts().preflight;
        let session_id = format!("emulation-{}", uuid::Uuid::new_v4());
        let workspace = SessionWorkspace::create(case_root, &session_id)
            .map_err(|error| EmulationRegistryError::Workspace(error.to_string()))?;
        let (disk, firmware, backend) = match build_session_disk(&workspace, parent) {
            Ok(parts) => parts,
            Err(error) => {
                workspace.remove_best_effort();
                return Err(error);
            }
        };
        if let Err(error) = prepare_linux_network_if_needed(
            guest.is_linux,
            options,
            &disk,
            &case_conn,
            case_root,
            case_id,
            data_source_id,
        ) {
            return Err(cleanup_prepare_failure(&workspace, &backend, error));
        }
        let maintenance = build_maintenance_for_guest(
            recovery_media.is_some(),
            guest.is_linux,
            parent.source_volume.is_some(),
            preflight,
        )
        .inspect_err(|_| {
            let _ = backend.stop();
            workspace.remove_best_effort();
        })?;
        let materials = prepare_single_materials(
            &workspace,
            &resources,
            materials::MachineSpec {
                firmware,
                guest_os: &guest.guest_os,
                disk_adapter: guest.disk_adapter,
                disk_adapter_reason: &guest.disk_adapter_reason,
                network_pci_slot: guest.network_pci_slot,
                derived_ntfs: parent.derived_ntfs.as_ref(),
            },
            ProvenanceIds {
                session_id: &session_id,
                case_id: &case_id.0,
                data_source_id: &data_source_id.0,
            },
            recovery_media.as_ref(),
            options,
            maintenance.as_ref(),
        );
        if let Err(error) = materials {
            let _ = backend.stop();
            workspace.remove_best_effort();
            return Err(error);
        }
        if let Err(error) = resources.validate() {
            return Err(cleanup_prepare_failure(&workspace, &backend, error.into()));
        }
        self.publish_descriptor_ready(
            ProvenanceIds {
                session_id: &session_id,
                case_id: &case_id.0,
                data_source_id: &data_source_id.0,
            },
            workspace,
            disk,
            backend,
            maintenance.is_some(),
            resources,
        )
    }

    /// Publishes the prepared session in `DescriptorReady`.
    fn publish_descriptor_ready(
        &self,
        ids: ProvenanceIds<'_>,
        workspace: SessionWorkspace,
        disk: Arc<CowDisk>,
        backend: EmulationBackendHandle,
        maintenance_media: bool,
        resources: emulation_services::emulation_plan::PreparedEmulationResources,
    ) -> Result<EmulationSessionStatus, EmulationRegistryError> {
        let status = descriptor_ready_status(
            ids.session_id,
            &DataSourceId(ids.data_source_id.to_owned()),
            disk.len(),
            maintenance_media,
        );
        self.insert_entry(
            ids.session_id.to_owned(),
            EmulationEntry {
                case_id: ids.case_id.to_owned(),
                status: status.clone(),
                workspace,
                disk: Some(disk),
                media: Vec::new(),
                media_plan: None,
                dependencies: resources.dependencies().to_vec(),
                source_resources: Some(resources),
                backend: Some(backend),
                vmware: None,
                boot_started_at: None,
                op_lock: Arc::new(Mutex::new(())),
            },
        )?;
        Ok(status)
    }
}

fn prepare_single_materials(
    workspace: &SessionWorkspace,
    resources: &emulation_services::emulation_plan::PreparedEmulationResources,
    spec: materials::MachineSpec<'_>,
    ids: ProvenanceIds<'_>,
    recovery: Option<&RecoveryMedia>,
    options: VmOptions,
    maintenance: Option<&materials::MaintenancePayload>,
) -> Result<(), EmulationRegistryError> {
    let guest = workspace::ProvenanceGuest {
        firmware: spec.firmware,
        options,
        disk_adapter: spec.disk_adapter,
        disk_adapter_reason: spec.disk_adapter_reason,
        maintenance_media: maintenance.is_some(),
        derived_ntfs: spec.derived_ntfs,
    };
    prepare_machine_materials(
        workspace,
        &resources.single_parent()?.identity,
        spec,
        recovery,
        options,
        maintenance,
    )?;
    let provenance = workspace::EmulationProvenance::new(
        ids,
        resources,
        guest,
        recovery.map(|media| workspace::RecoveryMediaProvenance {
            file_name: media.file_name(),
            length: media.length(),
            sha256: media.sha256(),
        }),
    )?;
    workspace
        .write_provenance(&provenance)
        .map_err(|error| EmulationRegistryError::Workspace(error.to_string()))
}

fn open_recovery_media(
    path: Option<&Path>,
) -> Result<Option<RecoveryMedia>, EmulationRegistryError> {
    path.map(RecoveryMedia::open)
        .transpose()
        .map_err(|error| EmulationRegistryError::RecoveryMedia(error.to_string()))
}

fn build_session_disk(
    workspace: &SessionWorkspace,
    parent: &emulation_services::emulation_plan::PreparedEmulationParent,
) -> Result<(Arc<CowDisk>, VmwareFirmware, EmulationBackendHandle), EmulationRegistryError> {
    let disk = Arc::new(CowDisk::create(
        workspace.overlay_path(),
        Arc::clone(&parent.provider),
        parent.identity.clone(),
        CowDiskConfig {
            source_volume: parent.source_volume,
            ..Default::default()
        },
    )?);
    if let Some(mapping) = parent.source_volume {
        mapping.seed_guest_boot_parameters(&disk)?;
    }
    let firmware = detect_firmware(&disk)?;
    let backend =
        emulation_backend::start(Arc::clone(&disk), workspace.root(), workspace.mount_point())
            .map_err(|error| EmulationRegistryError::Backend(error.to_string()))?;
    Ok((disk, firmware, backend))
}

fn descriptor_ready_status(
    session_id: &str,
    source: &DataSourceId,
    length: u64,
    maintenance: bool,
) -> EmulationSessionStatus {
    EmulationSessionStatus {
        session_id: session_id.to_string(),
        data_source_id: source.0.clone(),
        state: EmulationState::DescriptorReady,
        guest_phase: EmulationGuestPhase::Unknown,
        logical_length: length,
        maintenance_media: maintenance,
        error: None,
    }
}
