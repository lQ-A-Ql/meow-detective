use super::*;
use domain::DataSourcePlatform;

#[test]
fn topology_scope_and_edge_kinds_have_stable_storage_keys() {
    assert_eq!(TopologyScopeKind::PhysicalHost.as_str(), "physical_host");
    assert_eq!(TopologyScopeKind::Pve.as_str(), "pve");
    assert_eq!(TopologyScopeKind::Ceph.as_str(), "ceph");
    assert_eq!(
        TopologyScopeKind::VirtualMachine.as_str(),
        "virtual_machine"
    );
    assert_eq!(TopologyScopeKind::OsInstance.as_str(), "os_instance");
    assert_eq!(TopologyScopeKind::Kubernetes.as_str(), "kubernetes");
    assert_eq!(
        TopologyEdgeKind::ProvidesStorage.as_str(),
        "provides_storage"
    );
    assert_eq!(TopologyEdgeKind::Runs.as_str(), "runs");
}

#[test]
fn evidence_set_plan_discovers_supported_images_without_declaring_a_platform() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("node-b.raw"), b"raw").unwrap();
    std::fs::write(tmp.path().join("node-a.E01"), b"short").unwrap();
    std::fs::write(tmp.path().join("node-a.E02"), b"segment").unwrap();
    std::fs::write(tmp.path().join("notes.txt"), b"ignore").unwrap();

    let plan = plan_linux_evidence_set_import(tmp.path(), Some("host-set".to_string())).unwrap();

    assert_eq!(plan.import_set_name, "host-set");
    assert_eq!(plan.members.len(), 2);
    assert_eq!(plan.members[0].source_name, "node-a.E01");
    assert_eq!(plan.members[1].source_name, "node-b.raw");
    assert!(import_manifest_path(tmp.path(), &plan.import_set_id)
        .unwrap()
        .starts_with(tmp.path().join("import-sets")));
}

#[test]
fn evidence_set_plan_preserves_nested_member_order() {
    let tmp = tempfile::TempDir::new().unwrap();
    let server01 = tmp.path().join("server01");
    let server02 = tmp.path().join("server02");
    std::fs::create_dir_all(&server01).unwrap();
    std::fs::create_dir_all(&server02).unwrap();
    std::fs::write(server01.join("server01-disk01.E01"), b"e01").unwrap();
    std::fs::write(server01.join("server01-disk02.E01"), b"e01").unwrap();
    std::fs::write(server02.join("server02-disk01.raw"), b"raw").unwrap();

    let plan = plan_linux_evidence_set_import(tmp.path(), None).unwrap();
    let paths = plan
        .members
        .iter()
        .map(|member| {
            member
                .source_path
                .strip_prefix(&plan.root_path)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect::<Vec<_>>();

    assert_eq!(
        paths,
        vec![
            "server01/server01-disk01.E01",
            "server01/server01-disk02.E01",
            "server02/server02-disk01.raw",
        ]
    );
    assert_eq!(plan.members[2].member_index, 2);
}

#[test]
fn evidence_set_accepts_one_volume_member_and_rejects_empty_directories() {
    let tmp = tempfile::TempDir::new().unwrap();
    assert!(matches!(
        plan_linux_evidence_set_import(tmp.path(), None),
        Err(ClusterServiceError::NoSupportedImages)
    ));
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/shared-ext4/pv-0.raw.gz");
    std::io::copy(
        &mut flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap()),
        &mut std::fs::File::create(tmp.path().join("pv-0.raw")).unwrap(),
    )
    .unwrap();
    let plan = plan_linux_evidence_set_import(tmp.path(), None).unwrap();
    let configs = plan.member_import_configs().unwrap();
    assert_eq!(configs.len(), 1);
    let membership = configs[0].import_set.as_ref().unwrap();
    assert_eq!(membership.member_count, 1);
    assert_eq!(membership.member_index, 0);
    assert_eq!(membership.import_set_id, plan.import_set_id);
}

#[test]
fn evidence_set_member_configs_are_linux_scoped_not_cluster_profiled() {
    let tmp = tempfile::TempDir::new().unwrap();
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/shared-ext4");
    for index in 0..2 {
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                std::fs::File::open(fixture.join(format!("pv-{index}.raw.gz"))).unwrap(),
            ),
            &mut std::fs::File::create(tmp.path().join(format!("pv-{index}.raw"))).unwrap(),
        )
        .unwrap();
    }
    let plan = plan_linux_evidence_set_import(tmp.path(), None).unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let shared = plan.prepare_shared_sources(&cancel).unwrap();
    let configs = plan.member_import_configs_from_plan(shared).unwrap();

    assert_eq!(configs.len(), 2);
    assert_eq!(configs[0].platform, DataSourcePlatform::Linux);
    assert_eq!(configs[0].profile, None);
    assert_eq!(
        configs[0]
            .import_set
            .as_ref()
            .map(|value| value.import_set_id.as_str()),
        Some(plan.import_set_id.as_str())
    );
    assert!(std::sync::Arc::ptr_eq(
        configs[0].collection_plan.as_ref().unwrap(),
        configs[1].collection_plan.as_ref().unwrap()
    ));
    let shared = configs[0].collection_plan.as_ref().unwrap();
    assert!(shared
        .member_probe(0, &configs[0].source_path, &configs[0].kind)
        .unwrap()
        .candidates
        .is_empty());
    assert!(shared
        .member_probe(1, &configs[1].source_path, &configs[1].kind)
        .unwrap()
        .candidates
        .is_empty());
    assert_eq!(shared.logical_volume_candidates().len(), 1);
}

#[test]
fn manifest_verification_binds_the_exact_bytes_and_import_set() {
    let directory = tempfile::TempDir::new().unwrap();
    let file = directory.path().join("member");
    std::fs::write(&file, b"member metadata").unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let plan = LinuxEvidenceSetImportPlan {
        import_set_id: id.clone(),
        import_set_name: "Batch".into(),
        root_path: directory.path().to_owned(),
        members: vec![LinuxEvidenceSetMemberPlan {
            member_index: 0,
            source_path: file,
            source_name: "member".into(),
            source_kind: domain::DataSourceKind::Raw,
        }],
        skipped_entries: Vec::new(),
    };
    let bytes = render_linux_evidence_set_manifest(&plan).unwrap();
    verify_import_manifest_bytes(&bytes, &id).unwrap();
    assert!(verify_import_manifest_bytes(&bytes, "other").is_err());
    let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    value["members"][0]["sourceSizeBytes"] = 0.into();
    assert!(verify_import_manifest_bytes(&serde_json::to_vec(&value).unwrap(), &id).is_err());
    assert!(import_manifest_path(directory.path(), "../outside").is_err());
}

#[test]
fn evidence_set_manifest_write_is_atomic_and_readable() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("a.raw"), b"raw").unwrap();
    std::fs::write(tmp.path().join("b.raw"), b"raw").unwrap();
    std::fs::write(tmp.path().join("a.E02"), b"segment").unwrap();
    let plan = plan_linux_evidence_set_import(tmp.path(), None).unwrap();
    let case_root = tempfile::TempDir::new().unwrap();

    let manifest_path = write_linux_evidence_set_manifest(case_root.path(), &plan).unwrap();
    let manifest = std::fs::read_to_string(manifest_path).unwrap();

    assert!(manifest.contains(&plan.import_set_id));
    assert!(manifest.contains("\"memberCount\": 2"));
    assert!(manifest.contains("\"manifestDigest\": "));
    assert!(manifest.contains("\"sourceSizeBytes\": 3"));
    assert!(manifest.contains("\"hashStatus\": \"pending\""));
    assert!(manifest.contains("\"scanPolicy\": \"recursive-root-relative-v1\""));
    assert!(manifest.contains("\"secondary_e01_segment\""));
}

#[test]
fn ceph_scope_report_round_trips_and_rejects_path_components() {
    use ceph_reconstruction::cluster_scope::{
        read_ceph_scope_coverage_report, write_ceph_scope_coverage_report, CephScopeReportError,
    };
    let case_root = tempfile::TempDir::new().unwrap();
    let report = ceph_reconstruction::ceph_reconstruction::InventoryCoverageReport {
        policy: ceph_reconstruction::ceph_reconstruction::RbdReplicaPolicy::trusted_pool(
            8,
            3,
            2,
            "osdmap:epoch-17",
            Some(17),
            None,
        )
        .unwrap(),
        expected_count: 3,
        observed_count: 3,
        state: ceph_reconstruction::ceph_reconstruction::InventoryCoverageState::Complete,
        duplicate_inventory_ids: Vec::new(),
        duplicate_source_ids: Vec::new(),
        duplicate_osd_ids: Vec::new(),
        ceph_fsids: vec!["fsid".to_string()],
        diagnostics: Vec::new(),
    };
    write_ceph_scope_coverage_report(case_root.path(), "scope:ceph:1", &report).unwrap();
    assert_eq!(
        read_ceph_scope_coverage_report(case_root.path(), "scope:ceph:1").unwrap(),
        Some(report.clone())
    );
    assert!(matches!(
        write_ceph_scope_coverage_report(case_root.path(), "../escape", &report),
        Err(CephScopeReportError::InvalidClusterId)
    ));
}

#[path = "cluster_service/kubernetes.rs"]
mod kubernetes;

#[path = "cluster_service/topology_projection.rs"]
mod topology_projection;

#[path = "cluster_service/capability.rs"]
mod capability;

#[path = "cluster_service/kubernetes_parsers.rs"]
mod kubernetes_parsers;

#[path = "cluster_service/network_parser_resources.rs"]
mod network_parser_resources;
