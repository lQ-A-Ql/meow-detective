use super::workspace::{ProvenanceIds, SessionWorkspace};
use super::{
    EmulationEntry, EmulationRegistry, EmulationRegistryError, EmulationSessionStatus,
    EmulationState,
};
use app_services::mount_service::MountServiceError;
use domain::{CaseId, DataSourceId, DataSourceKind};
use evidence_emulation::{CowDisk, CowDiskConfig, VmOptions};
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
        facts: app_services::mount_service::EmulationPreflightFacts,
        options: VmOptions,
    ) -> Result<EmulationSessionStatus, EmulationRegistryError> {
        let guest = super::guest::guest_profile(facts.guest);
        let plan = facts
            .preflight
            .media_plan
            .as_ref()
            .ok_or_else(|| MountServiceError::Unsupported("missing media plan".into()))?;
        if !plan.blockers.is_empty() {
            return Err(MountServiceError::Unsupported(format!(
                "derived boot prerequisites: {}",
                plan.blockers.join(", ")
            ))
            .into());
        }
        let mut prepared = app_services::mount_service::plan_emulation_media(conn, case, source)?;
        prepared.media.sort_by_key(|(item, _)| {
            (
                Some(&item.id.0) != plan.boot_data_source_id.as_ref(),
                item.id.0.clone(),
            )
        });
        let reference =
            persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(conn)
                .current(&case.0, &source.0)
                .map_err(MountServiceError::from)?
                .0;
        let scope = app_services::mount_service::media_source_scope(conn, root, &reference)?;
        let session_id = format!("emulation-{}", uuid::Uuid::new_v4());
        let mut preparation = WorkspacePreparation(Some(
            SessionWorkspace::create(root, &session_id).map_err(workspace_error)?,
        ));
        let workspace = preparation.0.as_ref().expect("preparing workspace");
        let media = build_media(conn, root, case, workspace, &prepared)?;
        let selected = selected_logical_view(&prepared, &media)?;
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
            &prepared.dependencies,
        )?;
        scope.validate().map_err(MountServiceError::from)?;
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
                source_scope: Some(scope),
                dependency_ids: prepared
                    .dependencies
                    .iter()
                    .map(|item| item.source_id.clone())
                    .collect(),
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
    plan: &app_services::mount_service::EmulationMediaPlan,
    media: &[SessionMedia],
) -> Result<Arc<CowDisk>, EmulationRegistryError> {
    if plan.selected.kind != DataSourceKind::LvmLogicalVolume {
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
            &plan.selected.source_path,
            &parents,
        )?,
    )
}

fn build_media(
    conn: &rusqlite::Connection,
    root: &std::path::Path,
    case: &CaseId,
    workspace: &SessionWorkspace,
    plan: &app_services::mount_service::EmulationMediaPlan,
) -> Result<Vec<SessionMedia>, EmulationRegistryError> {
    let mut media = Vec::new();
    for (index, (source, reference)) in plan.media.iter().enumerate() {
        let parent =
            app_services::mount_service::prepare_media_parent(conn, root, case, source, reference)?;
        let directory = workspace.create_medium(index).map_err(workspace_error)?;
        let disk = Arc::new(CowDisk::create(
            directory.overlay_path(),
            parent.provider,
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
            source_id: source.id.0.clone(),
            source_path: source.source_path.to_string_lossy().into_owned(),
            workspace: directory,
            disk,
            identity: parent.identity,
            backend: Some(backend),
        });
    }
    Ok(media)
}

fn workspace_error(error: super::workspace::WorkspaceError) -> EmulationRegistryError {
    EmulationRegistryError::Workspace(error.to_string())
}
