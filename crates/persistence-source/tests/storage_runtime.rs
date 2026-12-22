use chrono::Utc;
use persistence_fjall::TimelineRecord;
use persistence_fjall::{
    clone_verified_generation_with_control, encode_key, ArtifactRecord, ArtifactRecordStore,
    CatalogEntryType, DatabaseConfig, FileEntryRecord, KeyPart, KeyspaceName, PersistMode,
    ScanDirection, VersionedEnvelope,
};
use persistence_source::runtime::{
    close_source_store_at_path, open_source_read_only, open_source_read_write, source_storage_root,
    ReadOnlyStorageRuntime, ReadWriteStorageRuntime, StorageRuntimeError,
};
use persistence_source::SourceWriteSession;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::CaseWriteSession;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use tempfile::tempdir;

fn prepare_source(root: &Path, source_id: &str) {
    let id = domain::DataSourceId(source_id.into());
    let control = SourceWriteSession::open_or_create(root, &id).unwrap();
    let path = persistence_source::control::bound_source_generation_root(&control, &id).unwrap();
    let runtime = ReadWriteStorageRuntime::open(path).unwrap();
    let source = runtime.source();
    let receipt = source
        .write_envelope(
            KeyspaceName::Meta,
            b"fixture-publication".to_vec(),
            &VersionedEnvelope::new("publication", 1, "fixture", source_id, 1, vec![]),
            PersistMode::SyncAll,
        )
        .unwrap();
    persistence_fjall::seal_source_generation_with_control(
        source.source_store(),
        source_id,
        "fixture",
        &hex::encode(receipt.batch_digest),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
}

#[test]
fn read_write_runtime_exposes_case_and_source_handles() {
    let root = tempdir().unwrap();
    let runtime = ReadWriteStorageRuntime::open(root.path()).unwrap();
    assert_eq!(runtime.source_root(), root.path());
    assert_eq!(runtime.case().source_root(), root.path());
    assert_eq!(runtime.source().source_root(), root.path());
}

#[test]
fn scoped_reads_pin_the_requested_store_and_release_it_when_the_request_ends() {
    let root = tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("second");
    drop(ReadWriteStorageRuntime::open(&first).unwrap());
    drop(ReadWriteStorageRuntime::open(&second).unwrap());
    persistence_source::runtime::with_read_request(|| {
        drop(ReadOnlyStorageRuntime::open(&first).unwrap());
        assert!(close_source_store_at_path(&first).unwrap().is_none());
        persistence_source::runtime::with_read_request(|| {
            let nested = ReadOnlyStorageRuntime::open(&second).unwrap();
            assert_eq!(nested.source_root(), second);
            assert!(close_source_store_at_path(&first).unwrap().is_none());
        });
        assert!(close_source_store_at_path(&second).unwrap().is_some());
        assert_eq!(
            ReadOnlyStorageRuntime::open(&first).unwrap().source_root(),
            first
        );
    });
    assert!(close_source_store_at_path(&first).unwrap().is_some());
}

#[test]
fn scoped_reads_reuse_alternating_sources_and_evict_the_least_recently_used() {
    use persistence_fjall::instrumentation;

    let root = tempdir().unwrap();
    let sources: Vec<_> = (0..9).map(|n| root.path().join(n.to_string())).collect();
    for source in &sources {
        drop(ReadWriteStorageRuntime::open(source).unwrap());
    }
    persistence_source::runtime::with_read_request(|| {
        instrumentation::reset();
        instrumentation::enable();
        for index in [0, 1, 0] {
            drop(ReadOnlyStorageRuntime::open(&sources[index]).unwrap());
        }
        let opens = instrumentation::snapshot().source_session_opens;
        instrumentation::disable();
        assert_eq!(opens, 2);
        for source in &sources[2..] {
            drop(ReadOnlyStorageRuntime::open(source).unwrap());
        }
        assert!(close_source_store_at_path(&sources[0]).unwrap().is_none());
        assert!(close_source_store_at_path(&sources[1]).unwrap().is_some());
    });
    for source in sources.iter().filter(|source| **source != sources[1]) {
        assert!(close_source_store_at_path(source).unwrap().is_some());
    }
}

#[test]
fn detail_store_handle_prevents_path_close() {
    let root = tempdir().unwrap();
    let id = domain::DataSourceId("source-detail-close".into());
    let control = SourceWriteSession::open_or_create(root.path(), &id).unwrap();
    let path = persistence_source::control::bound_source_generation_root(&control, &id).unwrap();
    drop(ReadWriteStorageRuntime::open(&path).unwrap());
    let held = persistence_source::runtime::require_source_store_for_write(&control).unwrap();
    drop(control);
    assert!(close_source_store_at_path(&path).unwrap().is_none());
    drop(held);
    assert!(close_source_store_at_path(&path).unwrap().is_some());
}

#[test]
fn explicit_generation_snapshot_survives_connection_moves_and_current_publication() {
    let root = tempdir().unwrap();
    let source_id = "pinned-source";
    let id = domain::DataSourceId(source_id.into());
    let case = CaseWriteSession::open_or_create(&root.path().join("app.db")).unwrap();
    case.run_migrations().unwrap();
    persistence_sqlite::test_fixtures::insert_case(&case, "case", "Pinned").unwrap();
    let mut storage = persistence_source::control::source_storage(source_id, Some("windows"), None);
    storage.import_state = "ready".into();
    DataSourceRepo::new(&case)
        .insert_with_storage(
            &domain::CaseId("case".into()),
            &domain::DataSource {
                id: id.clone(),
                name: "Pinned".into(),
                kind: domain::DataSourceKind::Raw,
                source_path: "evidence.raw".into(),
                imported_at: Utc::now(),
                provenance: Default::default(),
            },
            &storage,
        )
        .unwrap();
    prepare_source(root.path(), source_id);
    let control = SourceWriteSession::open_or_create(root.path(), &id).unwrap();
    let current = persistence_source::control::bound_source_generation_root(&control, &id).unwrap();
    let name = format!("source.fjall.build.analysis-{}", uuid::Uuid::new_v4());
    let pinned_path = current.parent().unwrap().join(&name);
    let current_store = persistence_source::runtime::open_store_for_write(&control)
        .unwrap()
        .unwrap();
    let (target, verified) = clone_verified_generation_with_control(
        &current_store,
        &current_store.database().read_snapshot(),
        source_id,
        &pinned_path,
        DatabaseConfig::default(),
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let artifacts = ArtifactRecordStore::from_source_store(target.clone());
    artifacts
        .upsert(
            &ArtifactRecord {
                id: "pinned-artifact".into(),
                data_source_id: source_id.into(),
                artifact_type: "BrowserHistory".into(),
                source_object_id: None,
                content_sha256: None,
                attrs: json!({
                    "title": "pinned",
                    "summary": "pinned",
                    "createdAt": "2026-12-09T00:00:00Z",
                    "attrs": {}
                }),
            },
            PersistMode::SyncAll,
        )
        .unwrap();
    verified
        .seal(&target, &name, &std::sync::atomic::AtomicBool::new(false))
        .unwrap();
    drop(artifacts);
    drop(target);
    let handle = persistence_source::runtime::open_source_generation_read_only(
        root.path(),
        source_id,
        &name,
    )
    .unwrap();
    let snapshot = handle.snapshot();
    let moved = Box::new((control, handle, snapshot));
    let repository =
        persistence_source::repositories::ArtifactRepo::from_snapshot(&moved.0, &moved.1, &moved.2);
    assert_eq!(repository.count().unwrap(), 1);
    assert_eq!(
        persistence_source::repositories::ArtifactRepo::new(&moved.0)
            .count()
            .unwrap(),
        0
    );
    let store = persistence_source::runtime::open_source_store_at_path(&pinned_path).unwrap();
    let artifacts = ArtifactRecordStore::from_source_store((*store).clone());
    let mut record = artifacts
        .get(&artifacts.read_snapshot(), source_id, "pinned-artifact")
        .unwrap()
        .unwrap();
    record.id = "later-artifact".into();
    artifacts.upsert(&record, PersistMode::SyncAll).unwrap();
    persistence_source::control::bind_generation(&moved.0, &name).unwrap();
    assert_eq!(repository.count().unwrap(), 1);
    assert_eq!(repository.list_by_family(None).unwrap().len(), 1);
    assert_eq!(
        persistence_source::repositories::ArtifactRepo::new(&moved.0)
            .count()
            .unwrap(),
        2,
    );
    let error = persistence_source::runtime::open_source_generation_read_only(
        root.path(),
        source_id,
        "source.fjall.build.analysis-missing",
    )
    .err()
    .unwrap();
    assert!(matches!(error, StorageRuntimeError::MissingRoot(_)));
}

#[test]
fn read_only_runtime_requires_an_existing_storage_layout() {
    let root = tempdir().unwrap();
    assert!(ReadOnlyStorageRuntime::open(root.path()).is_err());
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);

    let writable = ReadWriteStorageRuntime::open(root.path()).unwrap();
    drop(writable);
    let readonly = ReadOnlyStorageRuntime::open(root.path()).unwrap();
    assert_eq!(readonly.source_root(), root.path());
}

#[test]
fn source_runtime_uses_the_bound_case_source_layout() {
    let root = tempdir().unwrap();
    prepare_source(root.path(), "source-01");
    let expected = root
        .path()
        .join("sources")
        .join("source-01")
        .join("source.fjall")
        .canonicalize()
        .unwrap();
    assert_eq!(
        source_storage_root(root.path(), "source-01").unwrap(),
        expected
    );

    let source = open_source_read_write(root.path(), "source-01").unwrap();
    assert_eq!(source.source_root(), Path::new(&expected));
    assert_eq!(
        source.artifacts().objects_root(),
        root.path()
            .join("artifacts")
            .join("objects")
            .canonicalize()
            .unwrap()
    );
    drop(source);

    let source = open_source_read_only(root.path(), "source-01").unwrap();
    assert_eq!(source.source_root(), Path::new(&expected));
}

#[test]
fn source_id_must_be_a_single_path_component() {
    let root = tempdir().unwrap();
    for source_id in [
        "",
        ".",
        "..",
        "nested/source",
        r"nested\source",
        r"C:\source",
    ] {
        assert!(matches!(
            source_storage_root(root.path(), source_id),
            Err(StorageRuntimeError::InvalidSourceId(_))
        ));
    }
}

#[test]
fn read_only_source_reuses_an_active_write_handle() {
    let root = tempdir().unwrap();
    let id = domain::DataSourceId("source-shared".into());
    let control = SourceWriteSession::open_or_create(root.path(), &id).unwrap();
    let writable = persistence_source::runtime::open_source_for_build(&control, &id).unwrap();
    let readonly = ReadOnlyStorageRuntime::open(writable.source_root())
        .unwrap()
        .source();
    let record = FileEntryRecord {
        id: "shared-file".to_owned(),
        parent_id: None,
        data_source_id: "source-shared".to_owned(),
        path: "/shared.txt".to_owned(),
        name: "shared.txt".to_owned(),
        entry_type: CatalogEntryType::File,
        size: Some(1),
        ext: Some("txt".to_owned()),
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
        partition_index: None,
        unix_mode: None,
    };
    writable
        .catalog_upsert(&record, PersistMode::SyncData)
        .unwrap();
    persistence_fjall::seal_source_generation_with_control(
        writable.source_store(),
        &id.0,
        "shared",
        &"a".repeat(64),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let mut changed = record.clone();
    changed.size = Some(2);
    writable
        .catalog_upsert(&changed, PersistMode::SyncData)
        .expect_err("catalog writes are rejected after sealing");
    let snapshot = readonly.snapshot();
    assert_eq!(
        readonly
            .catalog_get(&snapshot, "source-shared", "shared-file")
            .unwrap(),
        Some(record)
    );
}

#[test]
fn concurrent_source_opens_share_one_fjall_database() {
    let root = tempdir().unwrap();
    prepare_source(root.path(), "source-concurrent");
    drop(open_source_read_write(root.path(), "source-concurrent").unwrap());
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let workers = (0..8)
        .map(|_| {
            let root = root.path().to_path_buf();
            let barrier = std::sync::Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                open_source_read_write(root, "source-concurrent").unwrap()
            })
        })
        .collect::<Vec<_>>();
    let handles = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(handles.len(), 8);
}

#[test]
fn source_runtime_reopens_after_handles_are_dropped() {
    let root = tempdir().unwrap();
    prepare_source(root.path(), "source-cached");
    drop(open_source_read_write(root.path(), "source-cached").unwrap());
    let reopened = open_source_read_only(root.path(), "source-cached").unwrap();
    assert_eq!(
        reopened.source_root(),
        source_storage_root(root.path(), "source-cached").unwrap()
    );
}

#[test]
fn incomplete_analysis_projection_hides_fjall_source_data_until_complete() {
    let root = tempdir().unwrap();
    let source_id = "source-projection-state";
    prepare_source(root.path(), source_id);
    let writable = open_source_read_write(root.path(), source_id).unwrap();
    let marker = |family: &str, kind: &str| {
        let key = encode_key(family, &[KeyPart::Text(source_id.to_owned())]).unwrap();
        let envelope = VersionedEnvelope::new(
            kind,
            1,
            format!("projection:{source_id}"),
            source_id,
            1,
            source_id.as_bytes().to_vec(),
        );
        writable
            .write_envelope(KeyspaceName::Meta, key, &envelope, PersistMode::SyncAll)
            .unwrap();
    };
    marker("projection", "source_projection_complete");
    let readonly = open_source_read_only(root.path(), source_id).unwrap();
    assert!(readonly
        .source_projection_complete(&readonly.snapshot(), source_id)
        .unwrap());

    marker("projection", "source_projection_building");
    assert!(!readonly
        .source_projection_complete(&readonly.snapshot(), source_id)
        .unwrap());
    marker("projection", "source_projection_complete");

    marker("analysis_projection_state", "analysis_projection_building");
    assert!(!readonly
        .source_projection_complete(&readonly.snapshot(), source_id)
        .unwrap());

    marker("analysis_projection", "analysis_projection_complete");
    marker("analysis_projection_state", "analysis_projection_complete");
    assert!(readonly
        .source_projection_complete(&readonly.snapshot(), source_id)
        .unwrap());
}

#[test]
fn source_facade_reads_and_writes_catalog_records_with_keyset_pages() {
    let root = tempdir().unwrap();
    let id = domain::DataSourceId("source-catalog".into());
    let control = SourceWriteSession::open_or_create(root.path(), &id).unwrap();
    let path = persistence_source::control::bound_source_generation_root(&control, &id).unwrap();
    let runtime = ReadWriteStorageRuntime::open(path).unwrap();
    let source = runtime.source();
    let record = FileEntryRecord {
        id: "file-1".to_owned(),
        parent_id: Some("root".to_owned()),
        data_source_id: "source-catalog".to_owned(),
        path: "/note.txt".to_owned(),
        name: "note.txt".to_owned(),
        entry_type: CatalogEntryType::File,
        size: Some(4),
        ext: Some("txt".to_owned()),
        deleted: false,
        hidden: false,
        system: false,
        read_only: false,
        archive: false,
        encrypted: Some(false),
        created: Some(Utc::now()),
        modified: None,
        accessed: None,
        changed: None,
        hash_sha256: Some("a".repeat(64)),
        partition_index: Some(0),
        unix_mode: None,
    };
    source
        .catalog_upsert(&record, PersistMode::SyncData)
        .unwrap();
    let snapshot = source.snapshot();
    let page = source
        .catalog_list_by_parent(
            &snapshot,
            "source-catalog",
            Some("root"),
            None,
            ScanDirection::Forward,
            10,
        )
        .unwrap();
    assert_eq!(page.records, vec![record.clone()]);
    assert_eq!(
        source
            .catalog_get(&snapshot, "source-catalog", "file-1")
            .unwrap(),
        Some(record)
    );
}

#[test]
fn source_facade_reads_and_writes_timeline_records() {
    let root = tempdir().unwrap();
    prepare_source(root.path(), "source-timeline");
    let source = open_source_read_write(root.path(), "source-timeline").unwrap();
    let event = TimelineRecord {
        parent_kind: persistence_source::store::TimelineParentKind::File,
        id: "event-1".to_owned(),
        data_source_id: "source-timeline".to_owned(),
        source_object_id: "file-1".to_owned(),
        event_type: "FILE_MODIFIED".to_owned(),
        timestamp: Utc::now(),
        title: "Changed".to_owned(),
        description: "Changed during test".to_owned(),
        parser_id: Some("test".to_owned()),
        parser_version: Some("1".to_owned()),
        confidence: Some(1.0),
        source_attribution: Some("fixture".to_owned()),
        attrs: BTreeMap::from([(String::from("key"), json!("value"))]),
    };
    source
        .timeline_upsert(&event, PersistMode::SyncData)
        .unwrap();
    let snapshot = source.snapshot();
    let page = source
        .timeline_list_by_type(
            &snapshot,
            "source-timeline",
            "FILE_MODIFIED",
            None,
            ScanDirection::Forward,
            10,
        )
        .unwrap();
    assert_eq!(page.records, vec![event]);
}
