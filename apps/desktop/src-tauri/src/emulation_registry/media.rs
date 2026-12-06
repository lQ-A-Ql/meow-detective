use super::workspace::{ProvenanceIds, SessionWorkspace};
use super::{
    EmulationEntry, EmulationRegistry, EmulationRegistryError, EmulationSessionStatus,
    EmulationState,
};
use domain::{CaseId, DataSourceId, DataSourceKind};
use evidence_emulation::{CowDisk, CowDiskConfig, VmOptions};
use source_reconstruction::mount_service::MountServiceError;
use std::{collections::BTreeMap, sync::Arc};

pub(super) struct SessionMedia {
    pub source_id: String,
    pub source_path: String,
    pub workspace: SessionWorkspace,
    pub disk: Arc<CowDisk>,
    pub identity: evidence_emulation::ParentIdentity,
    pub backend: Option<crate::emulation_backend::EmulationBackendHandle>,
}

struct WorkspacePreparation(Option<SessionWorkspace>);

impl Drop for WorkspacePreparation {
    fn drop(&mut self) {
        if let Some(workspace) = &self.0 {
            workspace.remove_best_effort();
        }
    }
}

impl SessionMedia {
    fn stop(&self) {
        if let Some(backend) = &self.backend {
            if let Err(error) = backend.stop() {
                tracing::error!(%error, "emulation media cleanup failed");
            }
        }
    }
}

impl Drop for SessionMedia {
    fn drop(&mut self) {
        self.stop();
    }
}

impl EmulationRegistry {
    pub(super) fn prepare_composed(
        &self,
        conn: &rusqlite::Connection,
        root: &std::path::Path,
        case: &CaseId,
        source: &DataSourceId,
        resources: source_reconstruction::mount_service::PreparedEmulationResources,
        options: VmOptions,
    ) -> Result<EmulationSessionStatus, EmulationRegistryError> {
        resources.validate()?;
        let facts = resources.facts();
        let guest = super::guest::guest_profile(facts.guest.clone());
        let plan = facts
            .preflight
            .media_plan
            .as_ref()
            .ok_or_else(|| MountServiceError::Unsupported("missing media plan".into()))?;
        let session_id = format!("emulation-{}", uuid::Uuid::new_v4());
        let mut preparation = WorkspacePreparation(Some(
            SessionWorkspace::create(root, &session_id).map_err(workspace_error)?,
        ));
        let workspace = preparation.0.as_ref().expect("preparing workspace");
        let media = build_media(workspace, &resources)?;
        let selected = selected_logical_view(resources.selected(), &media)?;
        super::prepare_linux_network_if_needed(true, options, &selected, conn, root, case, source)?;
        let ids = ProvenanceIds {
            session_id: &session_id,
            case_id: &case.0,
            data_source_id: &source.0,
        };
        super::media_materials::write_machine(
            workspace,
            &media,
            plan,
            &guest,
            options,
            ids,
            resources.dependencies(),
        )?;
        resources.validate()?;
        let status = EmulationSessionStatus {
            session_id: session_id.clone(),
            data_source_id: source.0.clone(),
            state: EmulationState::DescriptorReady,
            guest_phase: super::EmulationGuestPhase::Unknown,
            logical_length: selected.len(),
            maintenance_media: false,
            error: None,
        };
        self.insert_entry(
            session_id,
            EmulationEntry {
                case_id: case.0.clone(),
                status: status.clone(),
                workspace: preparation.0.take().expect("prepared workspace"),
                disk: Some(selected),
                media,
                media_plan: Some(plan.clone()),
                dependency_ids: resources
                    .dependencies()
                    .iter()
                    .map(|item| item.source_id.clone())
                    .collect(),
                source_resources: Some(resources),
                backend: None,
                vmware: None,
                boot_started_at: None,
                op_lock: Arc::new(std::sync::Mutex::new(())),
            },
        )?;
        Ok(status)
    }
}

fn selected_logical_view(
    selected: &domain::DataSource,
    media: &[SessionMedia],
) -> Result<Arc<CowDisk>, EmulationRegistryError> {
    if selected.kind != DataSourceKind::LvmLogicalVolume {
        return Err(
            MountServiceError::Unsupported("source has no emulation block view".into()).into(),
        );
    }
    let parents = media
        .iter()
        .map(|item| (item.source_path.clone(), item.disk.clone()))
        .collect::<BTreeMap<_, _>>();
    Ok(
        app_services::emulation_lvm_view::open_registered_lvm_cow_view(
            &selected.source_path,
            &parents,
        )?,
    )
}

fn build_media(
    workspace: &SessionWorkspace,
    resources: &source_reconstruction::mount_service::PreparedEmulationResources,
) -> Result<Vec<SessionMedia>, EmulationRegistryError> {
    let mut media = Vec::new();
    for (index, source) in resources.media().iter().enumerate() {
        let parent = source.parent();
        let directory = workspace.create_medium(index).map_err(workspace_error)?;
        let disk = Arc::new(CowDisk::create(
            directory.overlay_path(),
            parent.provider.clone(),
            parent.identity.clone(),
            CowDiskConfig::default(),
        )?);
        let backend = crate::emulation_backend::start(
            disk.clone(),
            directory.root(),
            directory.mount_point(),
        )
        .map_err(|error| EmulationRegistryError::Backend(error.to_string()))?;
        media.push(SessionMedia {
            source_id: source.source_id().0.clone(),
            source_path: source.source_path().to_string_lossy().into_owned(),
            workspace: directory,
            disk,
            identity: parent.identity.clone(),
            backend: Some(backend),
        });
    }
    Ok(media)
}

fn workspace_error(error: super::workspace::WorkspaceError) -> EmulationRegistryError {
    EmulationRegistryError::Workspace(error.to_string())
}
