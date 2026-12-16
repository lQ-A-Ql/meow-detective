use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::linux_topology_artifact_repo::LinuxTopologyArtifactRecord;

use super::{
    helpers::{edge_record, membership_record, scope_record},
    SourceTopologyFacts,
};
use crate::cluster_service::{
    kubernetes_inventory::KubernetesMemberArtifactInventory, Result, TopologyEdgeKind,
    TopologyMemberRole, TopologyScopeKind,
};

pub(super) fn observe(
    facts: &mut SourceTopologyFacts,
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    inventory: KubernetesMemberArtifactInventory,
) -> Result<()> {
    if inventory.artifacts.is_empty() {
        return Ok(());
    }
    let source = &facts.capture.source;
    let scope_id = format!("scope:kubernetes:{}", facts.projection_id);
    let ids = inventory
        .artifacts
        .iter()
        .map(|artifact| artifact.file_id.clone())
        .collect::<Vec<_>>();
    let mut files = FileRepo::new(connection).find_by_ids(&ids)?;
    facts.scopes.push(scope_record(
        &scope_id,
        &source.case_id,
        TopologyScopeKind::Kubernetes,
        "Kubernetes candidate scope".to_string(),
        "partial",
    ));
    let role = if inventory.control_plane_observed {
        TopologyMemberRole::ControlPlane
    } else {
        TopologyMemberRole::Unknown
    };
    facts.memberships.push(membership_record(
        &scope_id,
        &source.source_id,
        role,
        facts.member_index,
        "Kubernetes artifact paths",
    ));
    facts.edges.push(edge_record(
        &format!("scope:os:{}:{}", facts.projection_id, source.source_id),
        &scope_id,
        TopologyEdgeKind::Runs,
        "kubernetes artifact paths",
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
    facts.scope_file_basis.insert(scope_id, evidence);
    Ok(())
}
