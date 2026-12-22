use persistence_fjall::{
    clone_verified_generation_from_read_with_control, close_shared_source_stores_under,
    instrumentation, open_shared_source_store, seal_source_generation_with_control, ArtifactRecord,
    ArtifactRecordStore, CatalogEntryType, CatalogRecordStore, DatabaseConfig,
    DeletedRecoveryRecordStore, FileEntryRecord, FjallStorageError, KeyspaceName, ParserRecord,
    ParserRecordStore, PartitionRecordStore, PersistMode, ScanDirection, SourceReadHandle,
    SourceStore, TimelineRecord, TimelineRecordStore,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path, sync::atomic::AtomicBool};

fn fixture() -> (tempfile::TempDir, SourceStore) {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-workspaces/readonly-records");
    std::fs::create_dir_all(&directory).unwrap();
    let root = tempfile::tempdir_in(directory).unwrap();
    let store = (*open_shared_source_store(root.path().join("source"), DatabaseConfig::default())
        .unwrap())
    .clone();
    (root, store)
}

fn file(id: &str) -> FileEntryRecord {
    FileEntryRecord {
        id: id.into(),
        parent_id: None,
        data_source_id: "source".into(),
        path: format!("/etc/{id}"),
        name: id.into(),
        entry_type: CatalogEntryType::File,
        size: Some(42),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        read_only: false,
        archive: false,
        encrypted: None,
        created: None,
        modified: None,
        accessed: None,
        changed: None,
        hash_sha256: None,
        partition_index: Some(1),
        unix_mode: None,
    }
}

fn artifact(id: &str) -> ArtifactRecord {
    ArtifactRecord {
        id: id.into(),
        data_source_id: "source".into(),
        artifact_type: "Evidence".into(),
        source_object_id: Some("file".into()),
        content_sha256: None,
        attrs: serde_json::json!({"id": id}),
    }
}

fn event(id: &str) -> TimelineRecord {
    TimelineRecord {
        parent_kind: persistence_fjall::TimelineParentKind::File,
        id: id.into(),
        data_source_id: "source".into(),
        source_object_id: "file".into(),
        event_type: "FILE_MODIFIED".into(),
        timestamp: "2026-01-01T00:00:00Z".parse().unwrap(),
        title: id.into(),
        description: String::new(),
        parser_id: Some("parser".into()),
        parser_version: Some("1".into()),
        confidence: None,
        source_attribution: None,
        attrs: BTreeMap::new(),
    }
}

#[test]
fn readonly_catalog_preserves_snapshot_visibility_cursors_and_io_budgets() {
    let (_root, store) = fixture();
    let writer = CatalogRecordStore::from_source_store(store.clone());
    let records = [file("a"), file("b"), file("c")];
    writer.upsert_batch(&records, PersistMode::SyncAll).unwrap();
    let handle = store.database().read_handle();
    let reader = CatalogRecordStore::from_read_handle(&handle);
    let retained = reader.read_snapshot();
    writer.delete("source", "a", PersistMode::SyncAll).unwrap();
    instrumentation::enable();
    instrumentation::reset();
    let first = reader
        .list_all_bounded(
            &retained,
            "source",
            None,
            ScanDirection::Forward,
            2,
            16 * 1024,
        )
        .unwrap();
    let second = reader
        .list_all_bounded(
            &retained,
            "source",
            first.next_cursor.as_deref(),
            ScanDirection::Forward,
            2,
            16 * 1024,
        )
        .unwrap();
    assert_eq!(first.records, records[..2]);
    assert_eq!(second.records, records[2..]);
    assert!(second.next_cursor.is_none());
    assert_eq!(
        reader.get(&retained, "source", "a").unwrap(),
        Some(records[0].clone())
    );
    assert!(reader
        .get(&reader.read_snapshot(), "source", "a")
        .unwrap()
        .is_none());
    assert!(matches!(
        reader.list_all_bounded(&retained, "source", None, ScanDirection::Forward, 2, 1,),
        Err(FjallStorageError::ReadPageLimit { limit: 1, .. })
    ));
    let counters = instrumentation::snapshot();
    assert_eq!(counters.database_opens, 0);
    assert_eq!(counters.write_batches, 0);
    assert_eq!(counters.bytes_written, 0);
}

#[test]
fn readonly_record_queries_keep_retained_artifacts_timeline_and_parser_records() {
    let (_root, store) = fixture();
    let artifacts = ArtifactRecordStore::from_source_store(store.clone());
    let timeline = TimelineRecordStore::from_source_store(store.clone());
    let parsers = ParserRecordStore::from_source_store(store.clone());
    artifacts
        .upsert(&artifact("old"), PersistMode::SyncAll)
        .unwrap();
    timeline
        .upsert(&event("old"), PersistMode::SyncAll)
        .unwrap();
    let payload = serde_json::json!({"value": 1});
    let parser = ParserRecord {
        id: "parser".into(),
        data_source_id: "source".into(),
        family: "family".into(),
        kind: "kind".into(),
        status: "ready".into(),
        summary_sha256: hex::encode(Sha256::digest(
            serde_json::to_string(&payload).unwrap().as_bytes(),
        )),
        payload,
    };
    parsers.upsert(&parser, PersistMode::SyncAll).unwrap();
    let handle = store.database().read_handle();
    let artifact_reader = ArtifactRecordStore::from_read_handle(&handle);
    let timeline_reader = TimelineRecordStore::from_read_handle(&handle);
    let parser_reader = ParserRecordStore::from_read_handle(&handle);
    let retained = handle.read_snapshot();
    artifacts
        .delete("source", "old", PersistMode::SyncAll)
        .unwrap();
    timeline
        .delete("source", "old", PersistMode::SyncAll)
        .unwrap();
    assert_eq!(
        artifact_reader
            .list_by_source_object(
                &retained,
                "source",
                "file",
                None,
                ScanDirection::Forward,
                10,
            )
            .unwrap()
            .records,
        vec![artifact("old")]
    );
    assert_eq!(
        timeline_reader
            .list_by_source_object(
                &retained,
                "source",
                "file",
                None,
                ScanDirection::Forward,
                10,
            )
            .unwrap()
            .records,
        vec![event("old")]
    );
    assert_eq!(artifact_reader.count(&retained, Some("source")).unwrap(), 1);
    assert_eq!(
        parser_reader.get(&retained, "source", "parser").unwrap(),
        Some(parser)
    );
    assert!(PartitionRecordStore::from_read_handle(&handle)
        .list_by_source(&retained, "source", None, ScanDirection::Forward, 10,)
        .unwrap()
        .records
        .is_empty());
    assert!(DeletedRecoveryRecordStore::from_read_handle(&handle)
        .get_scan(&retained, "source", "missing")
        .unwrap()
        .is_none());
}

#[test]
fn readonly_handle_retains_native_owner_after_all_writer_handles_are_dropped() {
    let (root, store) = fixture();
    let writer = CatalogRecordStore::from_source_store(store.clone());
    writer.upsert(&file("a"), PersistMode::SyncAll).unwrap();
    let handle = store.database().read_handle();
    let reader = CatalogRecordStore::from_read_handle(&handle);
    drop(writer);
    drop(store);
    drop(handle);
    assert!(close_shared_source_stores_under(root.path())
        .unwrap()
        .is_none());
    let retained = reader.read_snapshot();
    assert_eq!(
        reader.get(&retained, "source", "a").unwrap(),
        Some(file("a"))
    );
    drop(reader);
    assert!(close_shared_source_stores_under(root.path())
        .unwrap()
        .is_none());
    drop(retained);
    assert!(close_shared_source_stores_under(root.path())
        .unwrap()
        .is_some());
}

#[test]
fn readonly_epoch_fences_observe_the_same_writer_epochs() {
    let (_root, store) = fixture();
    let handle = store.database().read_handle();
    let analysis = handle.analysis_update_sequence().unwrap();
    let catalog = handle.catalog_update_sequence().unwrap();
    drop(handle.analysis_update_fence(analysis).unwrap());
    drop(handle.catalog_update_fence(catalog).unwrap());
    store
        .write_raw(
            KeyspaceName::Meta,
            b"metadata".to_vec(),
            b"value".to_vec(),
            PersistMode::SyncAll,
        )
        .unwrap();
    assert_eq!(handle.analysis_update_sequence().unwrap(), analysis);
    assert!(matches!(
        handle.catalog_update_fence(catalog),
        Err(FjallStorageError::WriteConflict)
    ));
    ArtifactRecordStore::from_source_store(store)
        .upsert(&artifact("new"), PersistMode::SyncAll)
        .unwrap();
    assert!(matches!(
        handle.analysis_update_fence(analysis),
        Err(FjallStorageError::WriteConflict)
    ));
}

fn seal(store: &SourceStore) -> SourceReadHandle {
    seal_source_generation_with_control(
        store,
        "source",
        "original",
        &"a".repeat(64),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    store.database().read_handle()
}

#[test]
fn readonly_verified_clone_writes_only_the_new_generation_and_uses_captured_records() {
    let (root, store) = fixture();
    CatalogRecordStore::from_source_store(store.clone())
        .upsert(&file("file"), PersistMode::SyncAll)
        .unwrap();
    let artifacts = ArtifactRecordStore::from_source_store(store.clone());
    artifacts
        .upsert(&artifact("old"), PersistMode::SyncAll)
        .unwrap();
    let handle = seal(&store);
    let snapshot = handle.read_snapshot();
    artifacts
        .upsert(&artifact("new"), PersistMode::SyncAll)
        .unwrap();
    let before = handle.analysis_update_sequence().unwrap();
    let (target, verified) = clone_verified_generation_from_read_with_control(
        &handle,
        &snapshot,
        "source",
        root.path().join("target"),
        DatabaseConfig::default(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(handle.analysis_update_sequence().unwrap(), before);
    assert_eq!(
        handle.generation_manifest("source").unwrap().attempt_id,
        "original"
    );
    let copied = ArtifactRecordStore::from_source_store(target.clone());
    assert_eq!(
        copied
            .count(&copied.read_snapshot(), Some("source"))
            .unwrap(),
        1
    );
    copied
        .upsert(&artifact("target-only"), PersistMode::SyncAll)
        .unwrap();
    assert!(ArtifactRecordStore::from_read_handle(&handle)
        .get(&handle.read_snapshot(), "source", "target-only",)
        .unwrap()
        .is_none());
    assert_eq!(
        CatalogRecordStore::from_source_store(target.clone())
            .get(&target.database().read_snapshot(), "source", "file",)
            .unwrap(),
        Some(file("file"))
    );
    verified
        .seal(&target, "cloned", &AtomicBool::new(false))
        .unwrap();
}

#[test]
fn readonly_verified_clone_rejects_cancellation_and_unrelated_snapshots_before_target_writes() {
    let (root, store) = fixture();
    let handle = seal(&store);
    let snapshot = handle.read_snapshot();
    let cancelled = root.path().join("cancelled");
    assert!(matches!(
        clone_verified_generation_from_read_with_control(
            &handle,
            &snapshot,
            "source",
            &cancelled,
            DatabaseConfig::default(),
            &AtomicBool::new(true),
            |_| {},
        ),
        Err(FjallStorageError::Cancelled)
    ));
    assert!(!cancelled.exists());
    let other = SourceStore::open(root.path().join("other"), DatabaseConfig::default()).unwrap();
    let rejected = root.path().join("rejected");
    assert!(matches!(
        clone_verified_generation_from_read_with_control(
            &handle,
            &other.database().read_snapshot(),
            "source",
            &rejected,
            DatabaseConfig::default(),
            &AtomicBool::new(false),
            |_| {},
        ),
        Err(FjallStorageError::InvalidEnvelope(_))
    ));
    assert!(!rejected.exists());
}

#[test]
fn readonly_catalog_clone_copies_real_catalog_and_current_mutable_rows_without_upgrading_parent() {
    let (root, store) = fixture();
    CatalogRecordStore::from_source_store(store.clone())
        .upsert(&file("original"), PersistMode::SyncAll)
        .unwrap();
    let artifacts = ArtifactRecordStore::from_source_store(store.clone());
    artifacts
        .upsert(&artifact("before"), PersistMode::SyncAll)
        .unwrap();
    let handle = seal(&store);
    assert_eq!(
        handle
            .pin_verified_immutable_catalog("source", &AtomicBool::new(false))
            .unwrap(),
        handle.generation_manifest("source").unwrap()
    );
    artifacts
        .upsert(&artifact("current"), PersistMode::SyncAll)
        .unwrap();
    let before = handle.catalog_update_sequence().unwrap();
    let target = persistence_fjall::clone_catalog_generation_from_read_with_control(
        &handle,
        "source",
        root.path().join("catalog-target"),
        DatabaseConfig::default(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(handle.catalog_update_sequence().unwrap(), before);
    assert_eq!(
        handle.generation_manifest("source").unwrap().attempt_id,
        "original"
    );
    let catalog = CatalogRecordStore::from_source_store(target.clone());
    let copied_artifacts = ArtifactRecordStore::from_source_store(target.clone());
    assert_eq!(
        catalog
            .get(&catalog.read_snapshot(), "source", "original")
            .unwrap(),
        Some(file("original"))
    );
    assert_eq!(
        copied_artifacts
            .count(&copied_artifacts.read_snapshot(), Some("source"))
            .unwrap(),
        2
    );
    catalog
        .upsert(&file("target-only"), PersistMode::SyncAll)
        .unwrap();
    assert!(CatalogRecordStore::from_read_handle(&handle)
        .get(&handle.read_snapshot(), "source", "target-only",)
        .unwrap()
        .is_none());
    assert!(!target
        .database()
        .path()
        .join(persistence_fjall::SOURCE_GENERATION_SEAL_FILE)
        .exists());
    let cancelled = root.path().join("cancelled-catalog");
    assert!(matches!(
        persistence_fjall::clone_catalog_generation_from_read_with_control(
            &handle,
            "source",
            &cancelled,
            DatabaseConfig::default(),
            &AtomicBool::new(true),
            |_| {},
        ),
        Err(FjallStorageError::Cancelled)
    ));
    assert!(!cancelled.exists());
    let wrong_source = root.path().join("wrong-source-catalog");
    assert!(matches!(
        persistence_fjall::clone_catalog_generation_from_read_with_control(
            &handle,
            "other-source",
            &wrong_source,
            DatabaseConfig::default(),
            &AtomicBool::new(false),
            |_| {},
        ),
        Err(FjallStorageError::InvalidEnvelope(_))
    ));
    assert!(!wrong_source.exists());
}
