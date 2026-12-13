use crate::cluster_service::{
    discover_kubernetes_cluster_artifacts, discover_kubernetes_member_artifacts, TopologyScopeKind,
};
use domain::{CaseId, DataSourceId, EntryType, FileEntry, FileEntryId, KubernetesScopeId};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::linux_topology_scope_repo::{
    LinuxTopologyScopeRecord, LinuxTopologyScopeRepo,
};

#[test]
fn member_inventory_reads_source_catalog_without_writing_it() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source_id = DataSourceId("k8s-source".to_string());
    let database_path = tmp.path().join("source.db");
    let connection = persistence_sqlite::open_or_create_source(&database_path).unwrap();
    persistence_source::control::identity::configure_source_identity(&connection, &source_id.0)
        .unwrap();
    persistence_source::control::generation::configure_source_fjall(&connection, &database_path)
        .unwrap();
    let manifest = FileEntry {
        id: FileEntryId("file-manifest".to_string()),
        parent_id: None,
        data_source_id: source_id.clone(),
        path: "[P2]\\etc\\kubernetes\\manifests\\kube-apiserver.yaml".to_string(),
        name: "kube-apiserver.yaml".to_string(),
        entry_type: EntryType::File,
        size: Some(42),
        ext: Some("yaml".to_string()),
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: true,
        archive: false,
        unix_mode: Some(0o600),
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    };
    let mut entries = (0..512)
        .map(|index| FileEntry {
            id: FileEntryId(format!("other-{index}")),
            path: format!("/other/{index}"),
            name: index.to_string(),
            ..manifest.clone()
        })
        .collect::<Vec<_>>();
    entries.push(manifest);
    FileRepo::new(&connection).insert_batch(&entries).unwrap();

    let measurement =
        persistence_source::fjall::instrumentation::ProcessMeasurement::start().unwrap();
    let inventory = discover_kubernetes_member_artifacts(&connection, &source_id).unwrap();
    let counters = measurement.snapshot();
    assert!(counters.point_reads < 10, "{counters:?}");
    assert_eq!(counters.write_batches, 0);
    assert_eq!(inventory.data_source_id, source_id);
    assert_eq!(inventory.scanned_entries, 513);
    assert_eq!(inventory.artifacts.len(), 1);
    assert_eq!(inventory.artifacts[0].file_id.0, "file-manifest");
}

#[test]
fn cluster_inventory_rejects_a_non_kubernetes_topology_scope() {
    let connection = persistence_sqlite::connection::open_in_memory().unwrap();
    persistence_sqlite::migrations::runner::run_all(&connection).unwrap();
    connection
        .execute(
            "INSERT INTO cases (id, name, created_at, updated_at)
         VALUES ('case-k8s', 'case', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    LinuxTopologyScopeRepo::new(&connection)
        .insert(&LinuxTopologyScopeRecord {
            id: "scope:pve:1".to_string(),
            case_id: "case-k8s".to_string(),
            scope_kind: TopologyScopeKind::Pve.as_str().to_string(),
            name: "PVE".to_string(),
            identity_state: "unproven".to_string(),
            identity_fingerprint: None,
            status: "ready".to_string(),
            evidence_completeness: "complete".to_string(),
            diagnostics_json: "[]".to_string(),
        })
        .unwrap();

    let error = discover_kubernetes_cluster_artifacts(
        &connection,
        std::path::Path::new("D:/case"),
        &CaseId("case-k8s".to_string()),
        &KubernetesScopeId("scope:pve:1".to_string()),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        crate::cluster_service::ClusterServiceError::Unsupported
    ));
}

#[test]
fn member_inventory_retains_the_ordered_limit_while_visiting_every_catalog_page() {
    let source_id = DataSourceId("bounded-kubernetes".into());
    let root = tempfile::tempdir().unwrap();
    let database_path = root.path().join("source.db");
    let connection = persistence_sqlite::open_or_create_source(&database_path).unwrap();
    persistence_source::control::identity::configure_source_identity(&connection, &source_id.0)
        .unwrap();
    persistence_source::control::generation::configure_source_fjall(&connection, &database_path)
        .unwrap();
    let limit = crate::cluster_service::kubernetes_paths::MAX_KUBERNETES_ARTIFACTS;
    let count = limit + 17;
    let mut entries = (0..count)
        .map(|index| FileEntry {
            id: FileEntryId(format!("file-{:05}", count - index)),
            parent_id: None,
            data_source_id: source_id.clone(),
            path: format!("/etc/kubernetes/pki/cert-{index:05}.crt"),
            name: format!("cert-{index:05}.crt"),
            entry_type: EntryType::File,
            size: Some(index as u64),
            ext: Some("crt".into()),
            deleted: false,
            hidden: false,
            system: false,
            encrypted: false,
            read_only: true,
            archive: false,
            unix_mode: Some(0o600),
            created_at: None,
            modified_at: None,
            accessed_at: None,
            changed_at: None,
            hash_sha256: None,
        })
        .collect::<Vec<_>>();
    let wal = entries.last_mut().unwrap();
    wal.path = "/var/lib/etcd/member/wal/0000000000000000-0000000000000001.wal".into();
    wal.name = "0000000000000000-0000000000000001.wal".into();
    wal.ext = Some("wal".into());
    FileRepo::new(&connection).insert_batch(&entries).unwrap();
    let inventory = discover_kubernetes_member_artifacts(&connection, &source_id).unwrap();
    assert_eq!(inventory.scanned_entries, count as u64);
    assert_eq!(inventory.matched_entries, count);
    assert!(inventory.control_plane_observed);
    assert_eq!(inventory.artifacts.len(), limit);
    assert!(inventory.truncated);
    assert!(matches!(
        inventory.require_complete(),
        Err(crate::cluster_service::KubernetesParserError::Limit {
            actual, max, ..
        }) if actual == count && max == limit,
    ));
    for (index, artifact) in inventory.artifacts.iter().enumerate() {
        assert_eq!(
            artifact.path,
            format!("/etc/kubernetes/pki/cert-{index:05}.crt")
        );
        assert_eq!(
            artifact.kind,
            crate::cluster_service::KubernetesArtifactKind::Certificate
        );
    }
    drop(connection);
    root.close().unwrap();
}
