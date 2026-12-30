use persistence_source::repositories::CephOsdRepo;
use persistence_sqlite::repositories::StorageObjectRecord;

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
    let clusters = facts
        .ceph_osds
        .iter()
        .filter_map(|osd| osd.ceph_fsid.as_deref())
        .filter(|fsid| !fsid.trim().is_empty())
        .collect::<std::collections::BTreeSet<_>>();
    for fsid in clusters {
        let scope_id = format!("scope:ceph:{}:{fsid}", source.case_id);
        let mut scope = scope_record(
            &scope_id,
            &source.case_id,
            TopologyScopeKind::Ceph,
            format!("Ceph {fsid}"),
            "partial",
        );
        scope.identity_fingerprint = Some(fsid.into());
        facts.scopes.push(scope);
        facts.memberships.push(membership_record(
            &scope_id,
            &source.source_id,
            TopologyMemberRole::StorageNode,
            "Ceph OSD FSID",
        ));
        facts.storage_objects.push(StorageObjectRecord {
            id: format!("storage:ceph:{}:{fsid}", source.case_id),
            case_id: source.case_id.clone(),
            object_kind: "ceph_cluster".to_string(),
            name: format!("Ceph {fsid}"),
            identity_state: "candidate".to_string(),
            status: "discovered".to_string(),
            provenance_json: serde_json::json!({"scopeId": scope_id, "fsid": fsid}).to_string(),
        });
    }
    Ok(())
}
