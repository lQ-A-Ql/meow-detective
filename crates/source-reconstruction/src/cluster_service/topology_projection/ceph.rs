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
        let relations = facts.relations.entry(scope_id.clone()).or_default();
        for osd in facts
            .ceph_osds
            .iter()
            .filter(|osd| osd.ceph_fsid.as_deref() == Some(fsid))
        {
            relations.push(domain::investigation::RelationObservation {
                source_id: scope_id.clone(),
                target_id: format!("{scope_id}:osd:{}", osd.osd_uuid),
                source_label: scope.name.clone(),
                target_label: osd
                    .whoami
                    .map_or_else(|| osd.osd_uuid.clone(), |id| format!("OSD {id}")),
                role: "manages".into(),
                confidence: "proven".into(),
                file_id: None,
                version: Some(osd.id.clone()),
                observed_at: None,
                storage: None,
            });
            if let (Some(vg), Some(lv)) = (&osd.lvm_vg_uuid, &osd.lvm_lv_uuid) {
                relations.push(domain::investigation::RelationObservation {
                    source_id: format!("{scope_id}:osd:{}", osd.osd_uuid),
                    target_id: format!("lvm:{vg}:{lv}"),
                    source_label: osd.osd_uuid.clone(),
                    target_label: osd.lvm_lv_name.clone().unwrap_or_else(|| lv.clone()),
                    role: "consumes_storage".into(),
                    confidence: "proven".into(),
                    file_id: None,
                    version: Some(osd.id.clone()),
                    observed_at: None,
                    storage: Some(domain::investigation::StorageReference::LogicalVolume {
                        vg: vg.clone(),
                        lv: lv.clone(),
                    }),
                });
            }
        }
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
