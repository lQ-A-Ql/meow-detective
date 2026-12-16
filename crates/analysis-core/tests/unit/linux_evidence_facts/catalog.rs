use super::*;
use persistence_source::instrumentation;
use persistence_source::store::CatalogEntryType;
use persistence_source::store::CatalogRecordStore;
use persistence_source::store::PersistMode;
use persistence_source::store::ScanDirection;
use persistence_source::test_fixtures::encode_key;
use persistence_source::test_fixtures::KeyPart;

fn record(id: usize, path: &str) -> FileEntryRecord {
    FileEntryRecord {
        id: format!("record-{id:05}"),
        parent_id: None,
        data_source_id: "source".into(),
        path: path.into(),
        name: path.rsplit('/').next().unwrap().into(),
        entry_type: CatalogEntryType::File,
        size: Some(32),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        read_only: false,
        archive: false,
        encrypted: Some(false),
        created: None,
        modified: None,
        accessed: None,
        changed: None,
        hash_sha256: None,
        partition_index: Some(17),
        unix_mode: None,
    }
}

fn database(
    records: &[FileEntryRecord],
) -> (tempfile::TempDir, persistence_source::SourceWriteSession) {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../output/repair-2026-11-13/benchmark_pipeline/facts-catalog");
    std::fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::tempdir_in(scratch).unwrap();
    let connection = persistence_source::SourceWriteSession::open_or_create(
        root.path(),
        &DataSourceId("source".into()),
    )
    .unwrap();
    seed_catalog(&connection, records);
    (root, connection)
}

fn seed_catalog(connection: &persistence_source::SourceWriteSession, records: &[FileEntryRecord]) {
    let store = persistence_source::runtime::open_store_for_write(connection)
        .unwrap()
        .unwrap();
    CatalogRecordStore::from_source_store((*store).clone())
        .upsert_batch(records, PersistMode::SyncAll)
        .unwrap();
}

#[test]
fn indexed_facts_queries_do_not_read_unrelated_catalog_records() {
    let mut records = (0..1200)
        .map(|id| record(id, &format!("/ordinary/{id}.txt")))
        .collect::<Vec<_>>();
    for (offset, path) in [
        "/etc/hostname",
        "/usr/lib/os-release",
        "/etc/hosts",
        "/boot/vmlinuz-6.1",
        "/etc/kubernetes/manifests/api.yaml",
        "/etc/kubernetes/kubelet.conf",
        "/var/lib/docker/containers/a/config.v2.json",
        "/etc/hostname-os-release",
        "/ETC/HOSTNAME",
        "/etc/hostname.deleted",
    ]
    .iter()
    .enumerate()
    {
        records.push(record(1200 + offset, path));
    }
    records.last_mut().unwrap().deleted = true;
    let (_root, connection) = database(&records);
    let source = DataSourceId("source".into());
    let mut expected = [1200, 1201, 1202, 1203, 1204, 1205, 1206, 1208]
        .into_iter()
        .map(|index| records[index].clone())
        .map(persistence_source::repositories::file_entry)
        .collect::<Vec<_>>();
    expected.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.id.0.cmp(&right.id.0))
    });
    expected.dedup_by(|left, right| left.id == right.id);
    let _open = persistence_source::runtime::require_source_store(&connection).unwrap();
    instrumentation::enable();
    instrumentation::reset();
    let actual = collect_entries(&connection, &source).unwrap();
    let counters = instrumentation::snapshot();
    assert_eq!(
        serde_json::to_value(actual).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
    assert!(counters.point_reads < 64, "{counters:?}");
    assert_eq!(counters.scan_calls, 7);
    assert!(counters.scan_entries < 32, "{counters:?}");
}

#[test]
fn read_only_catalog_queries_do_not_require_artifact_payload_storage() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../output/repair-2026-11-13/benchmark_pipeline/facts-catalog");
    std::fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::tempdir_in(scratch).unwrap();
    let source = DataSourceId("source".into());
    let path = persistence_source::control::source_db_path(root.path(), &source);
    // Seed a catalog-only source without the case-level payload-store initializer.
    let connection =
        persistence_source::SourceWriteSession::open_at_path(&path, &source.0).unwrap();
    seed_catalog(&connection, &[record(0, "/etc/hostname")]);
    let artifacts = root.path().join("artifacts/objects");
    assert!(!artifacts.exists());
    let reader = persistence_source::SourceReadSession::open_at_path(&path).unwrap();
    let entries = collect_entries(&reader, &DataSourceId("source".into())).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, "/etc/hostname");
    assert!(!artifacts.exists());
}

#[test]
fn an_overflowing_query_returns_an_explicit_error() {
    let records = [
        record(0, "/etc/hostname"),
        record(1, "/etc/hostname"),
        record(2, "/etc/hostname"),
        record(3, "/etc/hosts"),
        record(4, "/etc/hostname-os-release"),
    ];
    let (_root, connection) = database(&records);
    assert!(read_entries(&connection, &DataSourceId("source".into()), 2).is_err());
}

#[test]
fn a_foreign_source_returns_a_catalog_error() {
    let (_root, connection) = database(&[record(0, "/etc/hostname")]);
    assert!(collect_entries(&connection, &DataSourceId("foreign".into())).is_err());
}

#[test]
fn catalog_scan_preserves_read_cancellation_and_timeout() {
    use persistence_sqlite::ReadCancellation;
    use std::sync::Arc;

    let (_root, connection) = database(&[record(0, "/etc/hostname")]);
    for timed_out in [false, true] {
        let control = Arc::new(ReadCancellation::default());
        let _scope = control.enter();
        if timed_out {
            control.time_out();
        } else {
            control.cancel();
        }
        let result = collect_entries(&connection, &DataSourceId("source".into()));
        if timed_out {
            assert!(matches!(result, Err(DbError::ReadTimedOut)));
        } else {
            assert!(matches!(result, Err(DbError::ReadCancelled)));
        }
    }
}

#[test]
fn corrupt_catalog_records_produce_visible_facts_diagnostics() {
    let (root, source_connection) = database(&[record(0, "/etc/hostname")]);
    let case_connection =
        persistence_sqlite::CaseWriteSession::open_or_create(&root.path().join("app.db")).unwrap();
    case_connection.run_migrations().unwrap();
    let case_id = domain::CaseId("facts-case".into());
    let now = chrono::Utc::now();
    persistence_sqlite::repositories::CaseRepo::new(&case_connection)
        .create(&domain::CaseMeta {
            id: case_id.clone(),
            name: "Facts corruption".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: now,
            updated_at: now,
        })
        .unwrap();
    let source_id = DataSourceId("source".into());
    let evidence = root.path().join("evidence");
    std::fs::create_dir_all(evidence.join("etc")).unwrap();
    std::fs::write(evidence.join("etc/hostname"), b"fixture-host\n").unwrap();
    let source = domain::DataSource {
        id: source_id.clone(),
        name: "Facts source".into(),
        kind: domain::DataSourceKind::LogicalDirectory,
        source_path: evidence,
        imported_at: now,
        provenance: domain::DataSourceProvenance::unknown(),
    };
    let mut storage =
        persistence_source::control::source_storage(&source_id.0, Some("linux"), None);
    storage.import_state = "ready".into();
    persistence_sqlite::repositories::DataSourceRepo::new(&case_connection)
        .insert_with_storage(&case_id, &source, &storage)
        .unwrap();
    let store = persistence_source::runtime::open_store_for_write(&source_connection)
        .unwrap()
        .unwrap();
    let prefix = encode_key("catalog.record", &[KeyPart::Text(source_id.0.clone())]).unwrap();
    let entries = store
        .database()
        .read_snapshot()
        .keyset(
            persistence_source::test_fixtures::KeyspaceName::CatalogRecords,
            &prefix,
            None,
            ScanDirection::Forward,
            1,
        )
        .unwrap();
    store
        .write_raw(
            persistence_source::test_fixtures::KeyspaceName::CatalogRecords,
            entries[0].key.clone(),
            b"damaged catalog envelope".to_vec(),
            PersistMode::SyncAll,
        )
        .unwrap();
    let facts = super::super::collect_linux_evidence_facts(
        &case_connection,
        root.path(),
        &case_id,
        &source_id,
    );
    assert!(facts
        .diagnostics
        .iter()
        .any(|message| message.contains("source catalog query failed")));
    assert!(facts.hostname.is_none());
}
