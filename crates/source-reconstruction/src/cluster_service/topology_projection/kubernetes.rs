use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::LinuxTopologyArtifactRecord;

use super::{
    helpers::{membership_record, scope_record},
    SourceTopologyFacts,
};
use crate::cluster_service::{
    kubernetes_inventory::KubernetesMemberArtifactInventory, Result, TopologyMemberRole,
    TopologyScopeKind,
};

pub(super) fn observe(
    facts: &mut SourceTopologyFacts,
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    inventory: KubernetesMemberArtifactInventory,
    configuration: &super::configuration::Configuration,
    root: &str,
) -> Result<()> {
    if inventory.artifacts.is_empty() {
        return Ok(());
    }
    let source = &facts.capture.source;
    let resources = &configuration.resources;
    let scope_id = match resources.identity() {
        Some(uid) => format!("scope:kubernetes:{}:{uid}", source.case_id),
        None => format!("scope:kubernetes:{}{root}", source.source_id),
    };
    let ids = inventory
        .artifacts
        .iter()
        .map(|artifact| artifact.file_id.clone())
        .collect::<Vec<_>>();
    let mut files = FileRepo::new(connection).find_by_ids(&ids)?;
    let mut scope = scope_record(
        &scope_id,
        &source.case_id,
        TopologyScopeKind::Kubernetes,
        "Kubernetes candidate scope".to_string(),
        "partial",
    );
    if let Some(uid) = resources.identity() {
        scope.name = format!("Kubernetes {uid}");
        scope.identity_fingerprint = Some(uid.into());
        scope.identity_state = "proven".into();
    }
    facts.scopes.push(scope);
    let mut relations = resources.relations(&scope_id);
    relations.push(super::helpers::source_storage(&scope_id, &source.source_id));
    facts
        .relations
        .entry(scope_id.clone())
        .or_default()
        .extend(relations);
    let role = if inventory.control_plane_observed {
        TopologyMemberRole::ControlPlane
    } else {
        TopologyMemberRole::Unknown
    };
    facts.memberships.push(membership_record(
        &scope_id,
        &source.source_id,
        role,
        "Kubernetes artifact paths",
    ));
    let mut evidence = Vec::with_capacity(inventory.artifacts.len());
    for artifact in inventory.artifacts {
        let file = files.remove(&artifact.file_id.0).ok_or_else(|| {
            persistence_sqlite::DbError::System(
                "Kubernetes topology catalog entry is missing".to_string(),
            )
        })?;
        facts.artifacts.push(LinuxTopologyArtifactRecord {
            scope_id: scope_id.clone(),
            data_source_id: artifact.data_source_id.0,
            file_id: Some(artifact.file_id.0),
            layer: "orchestration".to_string(),
            artifact_kind: artifact.kind.as_str().to_string(),
            parser: "kubernetes-path-detector".to_string(),
            status: "candidate_found".to_string(),
            diagnostics_json: "[]".to_string(),
            content_digest: None,
        });
        evidence.push(file);
    }
    facts
        .scope_file_basis
        .entry(scope_id)
        .or_default()
        .extend(evidence);
    Ok(())
}
