use std::sync::{atomic::AtomicBool, Arc};

use domain::structure::{NativeVersion, StructureRelationKind};
use persistence_sqlite::repositories::storage_object_repo::StorageObjectRepo;
use serde_json::{json, Value};

use super::*;

#[path = "unified_import_fixture.rs"]
mod unified_import;

#[test]
fn published_cephfs_version_binds_observed_pvc_and_rejects_receipt_changes() {
    let mut fixture = fixture();
    let result = materialize(&mut fixture, true);
    let workload_source = import_workload_observations(&mut fixture, CLUSTER_ID);
    let version = StorageObjectRepo::new(&fixture.case_conn)
        .version_for_source(&fixture.case_id.0, &result.data_source.id.0)
        .unwrap()
        .unwrap();
    assert_eq!(version.acquisition_ids.len(), 3);
    assert_eq!(
        version.native_object_id,
        ceph_reconstruction::ceph_reconstruction::cephfs_native_object_id(
            CEPH_SCOPE_ID,
            CLUSTER_ID,
            1,
        )
    );
    assert_eq!(version.parent_source_revisions.len(), 3);
    assert!(matches!(
        &version.native_versions[0],
        NativeVersion::CephFs {
            filesystem_id: 1,
            fsmap_epoch: 17,
            mdsmap_epoch: 19,
            ..
        }
    ));
    let selected = vec![
        result.data_source.id.0.clone(),
        workload_source.id.0.clone(),
    ];
    let graph = source_reconstruction::structure_facts::get_structure_fact_graph(
        &fixture.case_conn,
        fixture.root.path(),
        &fixture.case_id,
        &selected,
    )
    .unwrap();
    let binding = graph
        .nodes
        .iter()
        .find(|node| node.details["relationKind"] == "claim_backend_binding")
        .expect("PVC and PV observations bind to an available published version");
    assert_eq!(
        binding.details["targetId"],
        format!("version:{}", version.id.0)
    );
    assert_eq!(
        binding.details["attributes"]["contentCapability"],
        "bounded_preview"
    );
    assert!(binding.details["attributes"]["publicationReceipt"]
        .as_str()
        .is_some());
    assert!(binding.details["attributes"]["claimEvidence"]["fileId"]
        .as_str()
        .is_some());
    assert_eq!(
        binding.details["attributes"]["historicalContentAtObservation"],
        "unproven"
    );
    assert!(graph
        .edges
        .iter()
        .any(|edge| edge.kind == StructureRelationKind::ContentDependency
            && edge.role == "reads_published_version"));
    assert!(graph
        .nodes
        .iter()
        .any(|node| node.details["relationKind"] == "declares_claim"));
    assert!(!graph
        .nodes
        .iter()
        .any(|node| node.details["entityKind"] == "pod"
            && graph.edges.iter().any(|edge| edge.from == node.id
                && edge.kind == StructureRelationKind::ContentDependency)));
    let query_connection =
        persistence_sqlite::CaseReadSession::open(&fixture.root.path().join("app.db")).unwrap();
    let read_only = app_services::infrastructure_graph_service::get_infrastructure_graph(
        &query_connection,
        fixture.root.path(),
        &fixture.case_id,
    )
    .unwrap();
    let from_case_connection =
        app_services::infrastructure_graph_service::get_infrastructure_graph(
            &fixture.case_conn,
            fixture.root.path(),
            &fixture.case_id,
        )
        .unwrap();
    assert_eq!(
        transport::infrastructure_graph::graph(read_only).unwrap(),
        transport::infrastructure_graph::graph(from_case_connection).unwrap()
    );
    let repo = StructureViewAttemptRepo::new(&fixture.case_conn);
    let mut attempt = repo
        .find(&fixture.case_id.0, &result.data_source.id.0)
        .unwrap()
        .unwrap();
    attempt.receipt = if attempt.receipt == "f".repeat(64) {
        "e".repeat(64)
    } else {
        "f".repeat(64)
    };
    persistence_sqlite::test_fixtures::app_services::support::remove_derived_structure_attempt(
        &fixture.case_conn,
        &result.data_source.id.0,
    )
    .unwrap();
    repo.bind(&fixture.case_id.0, &attempt).unwrap();
    assert!(
        app_services::infrastructure_graph_service::get_infrastructure_graph(
            &fixture.case_conn,
            fixture.root.path(),
            &fixture.case_id,
        )
        .is_err()
    );
}

#[test]
fn browseable_namespace_without_file_content_keeps_volume_binding_unavailable() {
    let mut fixture = fixture();
    let mut namespace = namespace(true);
    namespace.entries[0].layout =
        Some(ceph_wire::CephFsFileLayout::new(65_536, 1, 65_536, 8, "").unwrap());
    let result = materialize_result_with_content(
        &mut fixture,
        &namespace,
        &present_assessment(),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(
        result.capability,
        domain::cephfs::CephFsSourceCapability::MetadataBrowseable
    );
    let workload_source = import_workload_observations(&mut fixture, CLUSTER_ID);
    let graph = source_reconstruction::structure_facts::get_structure_fact_graph(
        &fixture.case_conn,
        fixture.root.path(),
        &fixture.case_id,
        &[result.data_source.id.0, workload_source.id.0],
    )
    .unwrap();
    assert!(graph
        .nodes
        .iter()
        .any(|node| node.details["relationKind"] == "backend_binding"
            && node.details["attributes"]["backendState"] == "needs_evidence"));
    assert!(!graph
        .edges
        .iter()
        .any(|edge| edge.kind == StructureRelationKind::ContentDependency));
}

#[test]
fn configuration_cluster_alias_does_not_identify_a_native_ceph_backend() {
    let mut fixture = fixture();
    let result = materialize(&mut fixture, true);
    let workload = import_workload_observations(&mut fixture, "cluster-a");
    let graph = source_reconstruction::structure_facts::get_structure_fact_graph(
        &fixture.case_conn,
        fixture.root.path(),
        &fixture.case_id,
        &[result.data_source.id.0, workload.id.0],
    )
    .unwrap();
    assert!(!graph
        .edges
        .iter()
        .any(|edge| edge.kind == StructureRelationKind::ContentDependency));
    assert!(graph
        .nodes
        .iter()
        .any(|node| node.details["relationKind"] == "backend_binding"
            && node.details["attributes"]["backendState"] == "needs_evidence"));
}

fn import_workload_observations(fixture: &mut Fixture, cluster_id: &str) -> DataSource {
    let root = fixture.root.path().join("workload-evidence");
    let audit = root.join("var/log/kubernetes/audit.log");
    std::fs::create_dir_all(audit.parent().unwrap()).unwrap();
    let pvc = json!({
        "apiVersion": "v1", "kind": "PersistentVolumeClaim",
        "metadata": {"uid":"claim-1","name":"files","namespace":"app","resourceVersion":"4"},
        "spec": {"volumeName":"volume-1"}, "status": {"phase":"Bound"}
    });
    let pv = json!({
        "apiVersion": "v1", "kind": "PersistentVolume",
        "metadata": {"uid":"pv-1","name":"volume-1","resourceVersion":"5"},
        "status": {"phase":"Bound"},
        "spec": {
            "claimRef": {"uid":"claim-1","name":"files","namespace":"app"},
            "csi": {"driver":"cephfs.csi.ceph.com","volumeHandle":"static-files",
                "volumeAttributes": {"clusterID":cluster_id,"fsName":"cephfs-a","rootPath":"/","staticVolume":"true"}}
        }
    });
    let pod = json!({
        "apiVersion":"v1","kind":"Pod",
        "metadata":{"uid":"pod-1","name":"reader","namespace":"app","resourceVersion":"6"},
        "spec":{"nodeName":"node-a","volumes":[{"name":"files","persistentVolumeClaim":{"claimName":"files"}}]}
    });
    let bytes = format!(
        "{}\n{}\n{}",
        audit_response(pvc, "2026-07-19T00:00:00Z"),
        audit_response(pv, "2026-07-19T00:00:01Z"),
        audit_response(pod, "2026-07-19T00:00:02Z")
    );
    std::fs::write(&audit, bytes).unwrap();
    let config = import_core::import_precheck::prepare_import_source_config(
        &root.to_string_lossy(),
        domain::DataSourcePlatform::Linux,
        None,
    )
    .unwrap();
    let job = persistence_sqlite::repositories::job_repo::JobRepo::new(&fixture.case_conn)
        .create(&fixture.case_id.0, "S04 workload evidence")
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let counts = unified_import::execute(
        &mut fixture.case_conn,
        &fixture.case_id,
        fixture.root.path(),
        config,
        &job,
        unified_import::ImportSettings {
            cancel: &cancel,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: import_core::import_analysis::ImportAnalysisMode::MetadataOnly,
            capabilities:
                &app_services::structure_run_capabilities::StructureRunCapabilityPort::ordinary(),
        },
    )
    .unwrap();
    assert_eq!(counts.failed_count, 0);
    DataSourceRepo::new(&fixture.case_conn)
        .find_by_case(&fixture.case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.kind == DataSourceKind::LogicalDirectory)
        .unwrap()
}

fn audit_response(resource: Value, time: &str) -> Value {
    json!({
        "kind":"Event","apiVersion":"audit.k8s.io/v1","stage":"ResponseComplete",
        "auditID": format!("{}-{time}", resource["metadata"]["uid"].as_str().unwrap()),
        "requestReceivedTimestamp":time,"stageTimestamp":time,
        "verb":"get","responseStatus":{"code":200},"responseObject":resource
    })
}
