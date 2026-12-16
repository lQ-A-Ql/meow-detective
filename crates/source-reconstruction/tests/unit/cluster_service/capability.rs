use crate::cluster_service::{require_ceph_scope, require_kubernetes_scope};
use domain::{CaseId, CephScopeId, KubernetesScopeId};
use persistence_sqlite::repositories::linux_topology_scope_repo::{
    LinuxTopologyScopeRecord, LinuxTopologyScopeRepo,
};

#[test]
fn typed_capability_guards_reject_cross_layer_scope_ids() {
    let connection = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    persistence_sqlite::test_fixtures::insert_case(&connection, "case-capability", "capability")
        .unwrap();
    persistence_sqlite::test_fixtures::insert_source(
        &connection,
        "case-capability",
        "source-capability",
        "source",
        "raw",
        "source.raw",
    )
    .unwrap();
    let repo = LinuxTopologyScopeRepo::new(&connection);
    repo.insert(&LinuxTopologyScopeRecord {
        id: "scope:kubernetes:1".to_string(),
        case_id: "case-capability".to_string(),
        scope_kind: "kubernetes".to_string(),
        name: "Kubernetes".to_string(),
        identity_state: "candidate".to_string(),
        identity_fingerprint: None,
        status: "ready".to_string(),
        evidence_completeness: "complete".to_string(),
        diagnostics_json: "[]".to_string(),
    })
    .unwrap();
    persistence_sqlite::repositories::linux_topology_membership_repo::LinuxTopologyMembershipRepo::new(&connection)
        .insert(&persistence_sqlite::repositories::linux_topology_membership_repo::LinuxTopologyMembershipRecord {
            scope_id: "scope:kubernetes:1".into(),
            data_source_id: "source-capability".into(),
            role: "control_plane".into(),
            member_index: None,
            confidence: "candidate".into(),
            provenance_json: "{}".into(),
        })
        .unwrap();
    assert!(require_ceph_scope(
        &connection,
        &CaseId("case-capability".to_string()).0,
        &CephScopeId("scope:kubernetes:1".to_string()),
    )
    .is_err());
    assert!(require_kubernetes_scope(
        &connection,
        "case-capability",
        &KubernetesScopeId("scope:kubernetes:1".to_string()),
    )
    .is_ok());
}
