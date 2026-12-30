use super::Resources;
use crate::cluster_service::parse_kubernetes_audit_log;
use domain::investigation::StorageReference;
use serde_json::json;

#[test]
fn successful_audit_responses_bind_cluster_resources_and_exact_storage() {
    let uid = "00000000-0000-0000-0000-000000000001";
    let other = "00000000-0000-0000-0000-000000000002";
    let namespace =
        |id: &str| json!({"kind":"Namespace","metadata":{"uid":id,"name":"kube-system"}});
    let volume = json!({
        "kind":"PersistentVolume",
        "metadata":{"uid":"00000000-0000-0000-0000-000000000003","name":"data","resourceVersion":"7"},
        "spec":{"claimRef":{"uid":"00000000-0000-0000-0000-000000000004",
                 "namespace":"app","name":"data"},
                "csi":{"driver":"rbd.csi.ceph.com","volumeHandle":"disk",
           "volumeAttributes":{"clusterID":other,"staticVolume":"true","poolID":"17"}}}
    });
    let events = |code: u16, object| {
        let text = json!({
            "stage":"ResponseComplete","responseStatus":{"code":code},
            "stageTimestamp":"2025-01-01T00:00:00Z","responseObject":object
        });
        parse_kubernetes_audit_log(&text.to_string())
            .unwrap()
            .events
    };
    let mut resources = Resources::default();
    resources.observe("audit", &events(403, namespace(other)));
    assert_eq!(resources.identity(), None);
    let list = json!({"items":[namespace(uid),volume.clone(),volume]});
    resources.observe("audit", &events(200, list));
    assert_eq!(resources.identity(), Some(uid));
    let relations = resources.relations("scope");
    assert_eq!(relations.len(), 4);
    let usage = relations.iter().find(|r| r.storage.is_some()).unwrap();
    let claim = relations
        .iter()
        .find(|r| r.source_label == "app/data")
        .unwrap();
    assert_eq!(claim.target_id, usage.source_id);
    assert_eq!(
        claim.source_id,
        "scope:PersistentVolumeClaim:00000000-0000-0000-0000-000000000004"
    );
    assert_eq!(usage.version.as_deref(), Some("7"));
    assert_eq!(usage.observed_at, Some(1735689600));
    assert_eq!(
        usage.storage,
        Some(StorageReference::Rbd {
            fsid: other.into(),
            pool: Some(17),
            image: "disk".into(),
        })
    );
    resources.observe("other", &events(200, namespace(other)));
    assert_eq!(resources.identity(), None);
    assert!(resources
        .relations("scope")
        .iter()
        .all(|r| r.confidence == "candidate"));
    let mut partial = Resources::default();
    partial.observe("audit", &events(200, namespace(uid)));
    partial.mark_incomplete();
    assert_eq!(partial.identity(), None);
}
