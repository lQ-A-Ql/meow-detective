use super::*;
use domain::FileEntryId;
use persistence_source::repositories::filesystem_locator_repo::{
    FilesystemFileLocatorRecord, FilesystemLocatorRepo,
};

const CATALOG_FINGERPRINT: &str =
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn candidate(id: &str, partition_index: Option<usize>, path: &str) -> EvidenceCandidate {
    EvidenceCandidate {
        file_id: FileEntryId(id.to_string()),
        data_source_id: "derived-linux".to_string(),
        partition_index,
        path: path.to_string(),
        size: 32,
        encrypted: false,
        content_identity: format!("test:{id}"),
        companions: Vec::new(),
        modified_at: None,
        evidence_kind: "linux".to_string(),
        parser: "linux.web".to_string(),
        category: "LinuxArtifacts".to_string(),
    }
}

fn derived_source_connection() -> (tempfile::TempDir, persistence_source::SourceWriteSession) {
    let root = tempfile::tempdir().expect("create case root");
    let connection = persistence_source::control::open_source_db(
        root.path(),
        &domain::DataSourceId("derived-linux".to_owned()),
    )
    .expect("open source database");
    let source = domain::DataSource {
        id: domain::DataSourceId("derived-linux".into()),
        name: "VM root".into(),
        kind: domain::DataSourceKind::CephRbd,
        source_path: "derived.rbd".into(),
        imported_at: chrono::DateTime::parse_from_rfc3339("2026-07-18T00:00:00Z")
            .expect("parse fixture timestamp")
            .with_timezone(&chrono::Utc),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    persistence_source::repositories::datasource_repo::DataSourceRepo::new(&connection)
        .upsert_source_local_metadata(&domain::CaseId("case-1".into()), &source)
        .expect("insert derived source");
    let storage = persistence_source::runtime::open_source_read_write_at_path(
        root.path().join("sources/derived-linux/source.fjall"),
    )
    .expect("create Fjall source storage");
    let partitions = [1u32, 2u32]
        .into_iter()
        .map(
            |partition_index| persistence_source::store::PartitionRecord {
                id: format!("partition-{partition_index}"),
                data_source_id: "derived-linux".to_owned(),
                partition_index,
                name: format!("Partition {partition_index}"),
                kind_label: "XFS".to_owned(),
                status: "ready".to_owned(),
                type_guid: None,
                offset: 0,
                length: 4096,
                filesystem: Some("XFS".to_owned()),
                unlock_hint: None,
                lvm_vg_uuid: None,
                lvm_vg_name: None,
                lvm_lv_uuid: None,
                lvm_lv_name: None,
                lvm_pv_offsets_json: None,
                lvm_pv_sources_json: None,
                gpt_disk_guid: None,
                gpt_partition_uuid: None,
                filesystem_uuid: None,
            },
        )
        .collect::<Vec<_>>();
    storage
        .partition_replace_by_source(
            "derived-linux",
            &partitions,
            persistence_source::store::PersistMode::Buffer,
        )
        .expect("insert XFS partitions");
    storage
        .partition_projection_publish("derived-linux")
        .expect("publish XFS partitions");
    let receipt = storage
        .source_store()
        .write_raw(
            persistence_source::store::test_fixtures::KeyspaceName::Meta,
            b"candidate-order-fixture".to_vec(),
            b"xfs".to_vec(),
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
    persistence_source::store::seal_source_generation_with_control(
        storage.source_store(),
        "derived-linux",
        "candidate-order",
        &hex::encode(receipt.batch_digest),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let manifest = serde_json::json!({
        "materializerVersion": source_kernel::derived_source_catalog::CATALOG_MATERIALIZER_VERSION,
        "inputFingerprint": CATALOG_FINGERPRINT,
        "recordCount": 0,
        "directoryCount": 0,
        "totalSize": 0,
        "createdCount": 0,
        "modifiedCount": 0,
        "accessedCount": 0,
        "changedCount": 0,
        "catalogDigest": "",
        "partitionCount": 2,
        "partitionDigest": "",
    });
    persistence_source::repositories::source_meta_repo::SourceMetaRepo::new(&connection)
        .write("derived.catalog.manifest", &manifest.to_string())
        .expect("insert derived Catalog manifest");
    (root, connection)
}

fn locator_scope(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    partition_index: usize,
) -> String {
    let partition = PartitionRepo::new(connection)
        .find_by_data_source("derived-linux")
        .unwrap()
        .into_iter()
        .find(|partition| partition.partition_index as usize == partition_index)
        .unwrap();
    let candidate =
        evidence_access::file_service::preview_partition_candidate_from_record(&partition).unwrap();
    evidence_access::file_service::filesystem_locators::derived_filesystem_locator_scope(
        CATALOG_FINGERPRINT,
        &candidate,
    )
    .expect("build locator scope")
}

#[test]
fn derived_xfs_order_uses_partition_inode_then_path_without_dropping_candidates() {
    let (_root, connection) = derived_source_connection();
    let repo = FilesystemLocatorRepo::new(&connection);
    repo.replace_file_locators(
        "derived-linux",
        1,
        "XFS",
        &locator_scope(&connection, 1),
        &[FilesystemFileLocatorRecord {
            path: "var/www/first.php".to_string(),
            locator: "500".to_string(),
        }],
    )
    .expect("persist partition one locator");
    repo.replace_file_locators(
        "derived-linux",
        2,
        "XFS",
        &locator_scope(&connection, 2),
        &[
            FilesystemFileLocatorRecord {
                path: "var/www/a.php".to_string(),
                locator: "20".to_string(),
            },
            FilesystemFileLocatorRecord {
                path: "var/www/invalid.php".to_string(),
                locator: "not-an-inode".to_string(),
            },
            FilesystemFileLocatorRecord {
                path: "var/www/z.php".to_string(),
                locator: "10".to_string(),
            },
        ],
    )
    .expect("persist partition two locators");
    let mut candidates = vec![
        candidate("missing", Some(2), "var/www/missing.php"),
        candidate("inode-20", Some(2), "var/www/a.php"),
        candidate("null-partition", None, "var/www/zero.php"),
        candidate("partition-one", Some(1), "var/www/first.php"),
        candidate("invalid-locator", Some(2), "var/www/invalid.php"),
        candidate("inode-10", Some(2), "var/www/z.php"),
    ];
    let original_ids = candidates
        .iter()
        .map(|candidate| candidate.file_id.0.clone())
        .collect::<BTreeSet<_>>();

    order_candidates_for_extraction(&connection, DataSourcePlatform::Linux, &mut candidates);

    assert_eq!(
        candidates
            .iter()
            .map(|candidate| candidate.file_id.0.as_str())
            .collect::<Vec<_>>(),
        vec![
            "partition-one",
            "inode-10",
            "inode-20",
            "invalid-locator",
            "missing",
            "null-partition",
        ]
    );
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| candidate.file_id.0.clone())
            .collect::<BTreeSet<_>>(),
        original_ids
    );
}
