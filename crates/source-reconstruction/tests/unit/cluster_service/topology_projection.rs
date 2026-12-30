use crate::cluster_service::{observe_source_topology, SourceTopologyFacts};
use chrono::Utc;
use domain::{
    structure::{AcquisitionId, SourceCaptureRef, SourceRevisionRef},
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, EntryType, FileEntry,
    FileEntryId,
};
use persistence_source::repositories::CephOsdInventoryRecord;
use persistence_source::repositories::CephOsdRepo;
use persistence_source::repositories::DataSourceRepo;
use persistence_source::repositories::FileRepo;

#[test]
fn observation_uses_native_ceph_identity_and_source_local_configuration_evidence() {
    let fixture = SourceFixture::new(
        "node-a",
        &[
            "/etc/pve/qemu-server/100.conf",
            "[P1]/etc/pve/qemu-server/100.conf",
            "/etc/corosync/corosync.conf",
            "/etc/kubernetes/manifests/kube-apiserver.yaml",
            "/etc/os-release",
        ],
    );
    let osd = insert_osd(&fixture.connection, &fixture.capture.source.source_id);
    let connection = fixture.read_only();
    let facts =
        observe_source_topology(&connection, &fixture.capture, None, &false.into()).unwrap();
    assert_eq!(facts.capture, fixture.capture);
    let ids = facts
        .scopes
        .iter()
        .map(|scope| scope.id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        ids,
        std::collections::BTreeSet::from([
            "scope:os:node-a:",
            "scope:pve:node-a",
            "scope:pve:node-a:vm:100",
            "scope:pve:node-a[P1]",
            "scope:pve:node-a[P1]:vm:100",
            "scope:kubernetes:node-a",
            "scope:ceph:case-topology-facts:22222222-2222-2222-2222-222222222222",
        ])
    );
    assert_eq!(facts.scopes.len(), 7);
    assert_eq!(facts.memberships.len(), 7);
    assert_eq!(facts.edges.len(), 2);
    assert!(facts.scopes.iter().all(|scope| {
        scope.status == "partial"
            && scope.evidence_completeness == "partial"
            && scope.case_id == fixture.capture.source.case_id
    }));
    assert!(facts.memberships.iter().all(|member| {
        member.data_source_id == "node-a"
            && member.member_index.is_none()
            && member.confidence == "candidate"
    }));
    assert_eq!(
        facts.storage_objects[0].id,
        "storage:ceph:case-topology-facts:22222222-2222-2222-2222-222222222222"
    );
    assert_eq!(facts.storage_objects[0].object_kind, "ceph_cluster");
    assert_eq!(facts.storage_objects[0].status, "discovered");
    assert_eq!(facts.ceph_osds, vec![osd]);
    assert_eq!(facts.artifacts.len(), 1);
    assert_eq!(facts.artifacts[0].artifact_kind, "static_pod_manifest");
    assert_eq!(facts.artifacts[0].file_id.as_deref(), Some("node-a-file-3"));
    assert_eq!(facts.artifacts[0].status, "candidate_found");
    assert_eq!(facts.scope_file_basis["scope:pve:node-a"].len(), 2);
    assert_eq!(facts.scope_file_basis["scope:pve:node-a:vm:100"].len(), 1);
    assert_eq!(
        facts.scope_file_basis["scope:pve:node-a[P1]:vm:100"].len(),
        1
    );
    assert_eq!(
        facts.scope_file_basis["scope:kubernetes:node-a"][0].id.0,
        "node-a-file-3"
    );
    assert_source_assertions(&facts);
    let value = serde_json::to_value(&facts).unwrap();
    assert!(value["scopeFileBasis"].is_object());
    assert!(value["assertions"].is_array());
    assert_eq!(value["cephOsds"][0]["data_source_id"], "node-a");
    let restored: SourceTopologyFacts = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(restored).unwrap(), value);
    assert_eq!(
        serde_json::to_value(
            observe_source_topology(&connection, &fixture.capture, None, &false.into()).unwrap()
        )
        .unwrap(),
        value
    );
    assert_eq!(
        persistence_source::test_fixtures::source_control_changes(&connection),
        0
    );
}

#[test]
fn observation_needs_only_one_source_catalog_and_does_not_create_unobserved_scopes() {
    let fixture = SourceFixture::new(
        "plain",
        &[
            "/etc/os-release",
            "/var/log/messages",
            "notetc/pve/qemu-server/100.conf",
            "etc/pve-backup/qemu-server/100.conf",
            "/P1/notetc/pve/qemu-server/100.conf",
        ],
    );
    let connection = fixture.read_only();
    let facts =
        observe_source_topology(&connection, &fixture.capture, None, &false.into()).unwrap();
    assert_eq!(facts.scopes.len(), 1);
    assert_eq!(facts.scopes[0].scope_kind, "os_instance");
    assert_eq!(facts.memberships.len(), 1);
    assert!(facts.edges.is_empty());
    assert!(facts.artifacts.is_empty());
    assert!(facts.storage_objects.is_empty());
    assert_eq!(facts.scope_file_basis.len(), 1);
    assert!(facts.ceph_osds.is_empty());
    assert_eq!(facts.assertions.len(), 2);
    assert_source_assertions(&facts);
    assert!(!fixture.root.path().join("app.db").exists());
    assert_eq!(
        persistence_source::test_fixtures::source_control_changes(&connection),
        0
    );
}

#[test]
fn matching_paths_and_vm_numbers_do_not_establish_shared_cluster_identity() {
    let paths = [
        "etc/pve/qemu-server/100.conf",
        "/etc/kubernetes/manifests/kube-apiserver.yaml",
    ];
    let first = SourceFixture::new("node-a", &paths);
    let second = SourceFixture::new("node-b", &paths);
    let first_connection = first.read_only();
    let second_connection = second.read_only();
    let a =
        observe_source_topology(&first_connection, &first.capture, None, &false.into()).unwrap();
    let b =
        observe_source_topology(&second_connection, &second.capture, None, &false.into()).unwrap();
    assert_eq!(a.scopes.len(), 3);
    assert_eq!(b.scopes.len(), 3);
    assert!(a.scopes.iter().all(|left| {
        b.scopes.iter().all(|right| right.id != left.id)
            && !matches!(left.scope_kind.as_str(), "physical_host" | "os_instance")
    }));
    assert_eq!(
        a.scope_file_basis["scope:pve:node-a:vm:100"][0].path,
        paths[0]
    );
    assert_source_assertions(&a);
    assert_source_assertions(&b);
    assert_eq!(
        persistence_source::test_fixtures::source_control_changes(&first_connection),
        0
    );
    assert_eq!(
        persistence_source::test_fixtures::source_control_changes(&second_connection),
        0
    );
}

#[test]
fn observation_reuses_pve_path_and_kubernetes_member_role_detection() {
    let fixture = SourceFixture::new(
        "source-a",
        &[
            r"[P0]\etc\pve\qemu-server\200.conf",
            "/etc/pve/qemu-server/not-an-id.conf",
            "/var/lib/kubelet/config.yaml",
        ],
    );
    let connection = fixture.read_only();
    let facts =
        observe_source_topology(&connection, &fixture.capture, None, &false.into()).unwrap();
    let virtual_machines = facts
        .scopes
        .iter()
        .filter(|scope| scope.scope_kind == "virtual_machine")
        .collect::<Vec<_>>();
    assert_eq!(virtual_machines.len(), 1);
    assert_eq!(virtual_machines[0].id, "scope:pve:source-a[P0]:vm:200");
    let member = facts
        .memberships
        .iter()
        .find(|member| member.scope_id == "scope:kubernetes:source-a")
        .unwrap();
    assert_eq!(member.role, "unknown");
    assert_eq!(facts.artifacts[0].artifact_kind, "kubelet_config");
    assert_source_assertions(&facts);
    assert_eq!(
        persistence_source::test_fixtures::source_control_changes(&connection),
        0
    );
}

fn assert_source_assertions(facts: &SourceTopologyFacts) {
    assert!(facts.assertions.iter().all(|assertion| {
        assertion.source_data_source_id.as_deref() == Some(facts.capture.source.source_id.as_str())
            && assertion.case_id == facts.capture.source.case_id
            && assertion.confidence == "candidate"
    }));
    for (scope_id, files) in &facts.scope_file_basis {
        assert!(facts.scopes.iter().any(|scope| scope.id == *scope_id));
        for file in files {
            assert_eq!(file.data_source_id.0, facts.capture.source.source_id);
            assert!(facts.assertions.iter().any(|assertion| {
                assertion.subject_id == *scope_id
                    && assertion.source_file_id.as_deref() == Some(file.id.0.as_str())
                    && assertion.relation_kind == "observed_in"
            }));
        }
    }
    for member in &facts.memberships {
        let id = format!(
            "topology-membership:{}:{}:{}",
            member.scope_id, member.data_source_id, member.role
        );
        assert!(facts.assertions.iter().any(|assertion| assertion.id == id));
    }
    for edge in &facts.edges {
        let id = format!(
            "topology-edge:{}:{}:{}",
            edge.source_scope_id, edge.target_scope_id, edge.edge_kind
        );
        assert!(facts.assertions.iter().any(|assertion| assertion.id == id));
    }
}

struct SourceFixture {
    connection: persistence_source::SourceWriteSession,
    capture: SourceCaptureRef,
    root: tempfile::TempDir,
}

impl SourceFixture {
    fn new(source_id: &str, paths: &[&str]) -> Self {
        let scratch = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/native-topology-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let root = tempfile::TempDir::new_in(scratch).unwrap();
        let id = DataSourceId(source_id.to_string());
        let case_id = CaseId("case-topology-facts".to_string());
        let connection =
            persistence_source::SourceWriteSession::open_or_create(root.path(), &id).unwrap();
        DataSourceRepo::new(&connection)
            .upsert_source_local_metadata(
                &case_id,
                &DataSource {
                    id,
                    name: source_id.to_string(),
                    kind: DataSourceKind::Raw,
                    source_path: format!("{source_id}.raw").into(),
                    imported_at: Utc::now(),
                    provenance: DataSourceProvenance::unknown(),
                },
            )
            .unwrap();
        let files = paths
            .iter()
            .enumerate()
            .map(|(index, path)| catalog_entry(source_id, index, path))
            .collect::<Vec<_>>();
        FileRepo::new(&connection).insert_batch(&files).unwrap();
        let store = persistence_source::runtime::open_store_for_write(&connection)
            .unwrap()
            .unwrap();
        persistence_source::store::replace_source_generation(
            &store,
            source_id,
            "topology-facts-test",
            &"a".repeat(64),
        )
        .unwrap();
        let capture = SourceCaptureRef::new(
            SourceRevisionRef {
                case_id: case_id.0,
                source_id: source_id.to_string(),
                revision: 7,
            },
            AcquisitionId("acquisition-a".to_string()),
        )
        .unwrap();
        Self {
            connection,
            capture,
            root,
        }
    }

    fn read_only(&self) -> persistence_source::SourceReadSession {
        let path = persistence_source::control::source_db_path(
            self.root.path(),
            &DataSourceId(self.capture.source.source_id.clone()),
        );
        let connection = persistence_source::SourceReadSession::open_at_path(&path).unwrap();
        assert!(
            persistence_source::test_fixtures::source_control_is_read_only(&connection).unwrap()
        );
        connection
    }
}

fn catalog_entry(source_id: &str, index: usize, path: &str) -> FileEntry {
    FileEntry {
        id: FileEntryId(format!("{source_id}-file-{index}")),
        parent_id: None,
        data_source_id: DataSourceId(source_id.to_string()),
        path: path.to_string(),
        name: path.rsplit('/').next().unwrap().to_string(),
        entry_type: EntryType::File,
        size: Some(1),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: true,
        archive: false,
        unix_mode: Some(0o644),
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    }
}

fn insert_osd(
    connection: &persistence_source::SourceWriteSession,
    source_id: &str,
) -> CephOsdInventoryRecord {
    let record = CephOsdInventoryRecord {
        id: "osd-0".to_string(),
        data_source_id: source_id.to_string(),
        partition_index: Some(0),
        lvm_vg_uuid: None,
        lvm_vg_name: None,
        lvm_lv_uuid: None,
        lvm_lv_name: None,
        osd_uuid: "11111111-1111-1111-1111-111111111111".to_string(),
        ceph_fsid: Some("22222222-2222-2222-2222-222222222222".to_string()),
        whoami: Some(0),
        device_role: "block".to_string(),
        device_size: 1,
        birth_time_seconds: 1,
        birth_time_nanoseconds: 0,
        description: "osd".to_string(),
        is_multi: false,
        selected_epoch: Some(1),
        valid_label_count: 1,
        label_health: "valid".to_string(),
        osd_key_present: false,
        kv_backend: None,
        bluefs_enabled: None,
        ceph_version_when_created: None,
        require_osd_release: None,
        sanitized_metadata_json: "{}".to_string(),
    };
    CephOsdRepo::new(connection)
        .replace_for_data_source_with_device_bindings(
            source_id,
            std::slice::from_ref(&record),
            &[],
            &[],
        )
        .unwrap();
    record
}
