use persistence_source::repositories::ceph_osd_repo::CephOsdRepo;
use persistence_sqlite::repositories::storage_object_repo::StorageObjectRecord;

use super::{
    helpers::{membership_record, scope_record},
    SourceTopologyFacts,
};
use crate::cluster_service::{Result, TopologyMemberRole, TopologyScopeKind};

pub(super) fn observe(
    facts: &mut SourceTopologyFacts,
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
) -> Result<()> {
    let source = &facts.capture.source;
    facts.ceph_osds = CephOsdRepo::new(connection).find_by_data_source(&source.source_id)?;
    if facts.ceph_osds.is_empty() {
        return Ok(());
    }
    let scope_id = format!("scope:ceph:{}", facts.projection_id);
    facts.scopes.push(scope_record(
        &scope_id,
        &source.case_id,
        TopologyScopeKind::Ceph,
        "Ceph candidate scope".to_string(),
        "partial",
    ));
    facts.memberships.push(membership_record(
        &scope_id,
        &source.source_id,
        TopologyMemberRole::StorageNode,
        facts.member_index,
        "source-local artifact projection",
    ));
    facts.storage_objects.push(StorageObjectRecord {
        id: format!("storage:ceph:{}", facts.projection_id),
        case_id: source.case_id.clone(),
        object_kind: "ceph_cluster".to_string(),
        name: "Ceph storage cluster".to_string(),
        identity_state: "candidate".to_string(),
        status: "discovered".to_string(),
        provenance_json: serde_json::json!({"scopeId": scope_id}).to_string(),
    });
    Ok(())
}
