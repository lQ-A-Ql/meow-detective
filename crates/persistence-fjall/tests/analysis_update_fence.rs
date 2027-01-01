use std::{collections::BTreeMap, path::Path, sync::atomic::AtomicBool};

use persistence_fjall::{
    encode_key, ArtifactRecord, ArtifactRecordStore, FjallStorageError, KeyPart, KeyspaceName,
    PersistMode, ScanBounds, SegmentLimits, SourceStore, TimelineRecord, TimelineRecordStore,
    VersionedEnvelope, WriteAction, WriteSessionConfig,
};

fn fixture() -> (tempfile::TempDir, SourceStore) {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/analysis-update-fence");
    std::fs::create_dir_all(&directory).unwrap();
    let root = tempfile::tempdir_in(directory).unwrap();
    let store = SourceStore::open(root.path().join("source.fjall"), Default::default()).unwrap();
    (root, store)
}

fn artifact(id: &str) -> ArtifactRecord {
    ArtifactRecord {
        id: id.into(),
        data_source_id: "source".into(),
        artifact_type: "AnalysisEvidence".into(),
        source_object_id: Some("file".into()),
        content_sha256: None,
        attrs: serde_json::json!({"value": id}),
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
        description: "Actual timeline evidence".into(),
        parser_id: Some("timeline.file_modified".into()),
        parser_version: Some("1".into()),
        confidence: None,
        source_attribution: None,
        attrs: BTreeMap::new(),
    }
}

fn rejects_prior_sequence(store: &SourceStore, sequence: u64) {
    assert!(store.analysis_update_sequence().unwrap() > sequence);
    assert!(matches!(
        store.analysis_update_fence(sequence),
        Err(FjallStorageError::WriteConflict)
    ));
}

#[test]
fn snapshot_identity_distinguishes_databases_and_writes_with_unchanged_counts() {
    let (_root, store) = fixture();
    let (_other_root, other) = fixture();
    let records = TimelineRecordStore::from_source_store(store.clone());
    let mut record = event("event");
    records
        .upsert_batch(std::slice::from_ref(&record), PersistMode::SyncAll)
        .unwrap();
    TimelineRecordStore::from_source_store(other.clone())
        .upsert_batch(std::slice::from_ref(&record), PersistMode::SyncAll)
        .unwrap();
    let first = store.database().read_snapshot();
    let identity = first.identity().unwrap();
    assert!(identity.matches(&store.database().read_snapshot()));
    assert!(!identity.matches(&other.database().read_snapshot()));
    record.title = "changed".into();
    records
        .upsert_batch(&[record], PersistMode::SyncAll)
        .unwrap();
    assert!(!identity.matches(&store.database().read_snapshot()));
    assert!(identity.matches(&first));
}

#[test]
fn search_metadata_writes_preserve_analysis_fence_and_change_catalog_fence() {
    let (_root, store) = fixture();
    let analysis = store.analysis_update_sequence().unwrap();
    let catalog = store.catalog_update_sequence().unwrap();
    let key = encode_key("search", &[KeyPart::Text("source".into())]).unwrap();
    let envelope = VersionedEnvelope::from_serializable(
        "search_projection_generation",
        2,
        "search:source",
        "source",
        1,
        &serde_json::json!({"generation": "published-search"}),
    )
    .unwrap();
    store
        .write_envelope(KeyspaceName::Meta, key, &envelope, PersistMode::SyncAll)
        .unwrap();
    assert_eq!(store.analysis_update_sequence().unwrap(), analysis);
    drop(store.analysis_update_fence(analysis).unwrap());
    assert!(matches!(
        store.catalog_update_fence(catalog),
        Err(FjallStorageError::WriteConflict)
    ));
}

#[test]
fn record_and_index_raw_writes_and_deletes_invalidate_analysis_fence() {
    let (_root, store) = fixture();
    ArtifactRecordStore::from_source_store(store.clone())
        .upsert_batch(&[artifact("artifact")], PersistMode::SyncAll)
        .unwrap();
    TimelineRecordStore::from_source_store(store.clone())
        .upsert_batch(&[event("timeline")], PersistMode::SyncAll)
        .unwrap();
    for keyspace in [
        KeyspaceName::ArtifactRecords,
        KeyspaceName::ArtifactIndexes,
        KeyspaceName::TimelineRecords,
        KeyspaceName::TimelineIndexes,
    ] {
        let entry = store
            .database()
            .read_snapshot()
            .range_keyset(keyspace, ScanBounds::unbounded(), None, 1)
            .unwrap()
            .remove(0);
        let before_put = store.analysis_update_sequence().unwrap();
        store
            .write_raw(
                keyspace,
                entry.key.clone(),
                entry.value,
                PersistMode::SyncAll,
            )
            .unwrap();
        rejects_prior_sequence(&store, before_put);
        let before_delete = store.analysis_update_sequence().unwrap();
        store
            .database()
            .write_batch(
                &[WriteAction::Delete {
                    keyspace,
                    key: entry.key.clone(),
                }],
                PersistMode::SyncAll,
            )
            .unwrap();
        rejects_prior_sequence(&store, before_delete);
        assert!(store
            .database()
            .read_snapshot()
            .get(keyspace, &entry.key)
            .unwrap()
            .is_none());
    }
}

#[test]
fn transactional_and_independent_record_updates_and_streamed_deletion_are_protected() {
    let (_root, store) = fixture();
    let artifacts = ArtifactRecordStore::from_source_store(store.clone());
    let timeline = TimelineRecordStore::from_source_store(store.clone());
    let initial = store.analysis_update_sequence().unwrap();
    artifacts
        .upsert_batch(&[artifact("first")], PersistMode::SyncAll)
        .unwrap();
    rejects_prior_sequence(&store, initial);
    let before_independent = store.analysis_update_sequence().unwrap();
    artifacts
        .upsert_batch_independent(&[artifact("second")], PersistMode::SyncAll)
        .unwrap();
    rejects_prior_sequence(&store, before_independent);
    artifacts
        .rebuild_metrics_for_source_with_control(
            "source",
            PersistMode::SyncAll,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
    let before_artifact_deletion = store.analysis_update_sequence().unwrap();
    assert_eq!(
        artifacts
            .delete_by_source_object_where("source", "file", PersistMode::SyncAll, |_| true)
            .unwrap(),
        2
    );
    rejects_prior_sequence(&store, before_artifact_deletion);
    let before_timeline = store.analysis_update_sequence().unwrap();
    timeline
        .upsert_batch(&[event("first")], PersistMode::SyncAll)
        .unwrap();
    rejects_prior_sequence(&store, before_timeline);
    let before_timeline_independent = store.analysis_update_sequence().unwrap();
    timeline
        .upsert_batch_independent(&[event("second")], PersistMode::SyncAll)
        .unwrap();
    rejects_prior_sequence(&store, before_timeline_independent);
    timeline
        .rebuild_count_indexes_with_control(
            "source",
            PersistMode::SyncAll,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
    let before_timeline_deletion = store.analysis_update_sequence().unwrap();
    assert_eq!(
        timeline
            .delete_by_source_object_where("source", "file", PersistMode::SyncAll, |_| true)
            .unwrap(),
        2
    );
    rejects_prior_sequence(&store, before_timeline_deletion);
}

#[test]
fn failed_streamed_replacement_preserves_the_analysis_sequence_and_original_records() {
    let (_root, store) = fixture();
    let timeline = TimelineRecordStore::from_source_store(store.clone());
    let original = event("original");
    timeline
        .upsert_batch(std::slice::from_ref(&original), PersistMode::SyncAll)
        .unwrap();
    let sequence = store.analysis_update_sequence().unwrap();
    let mut batches = 0;
    let result = timeline.replace_by_parser_prefix_parallel(
        "source",
        "timeline.file_",
        "interrupted",
        PersistMode::SyncAll,
        SegmentLimits::default_limits(),
        WriteSessionConfig::default(),
        &AtomicBool::new(false),
        || {
            batches += 1;
            if batches == 1 {
                Ok(Some(vec![event("replacement")]))
            } else {
                Err(std::io::Error::other("producer interrupted"))
            }
        },
    );
    assert!(result.is_err());
    assert_eq!(store.analysis_update_sequence().unwrap(), sequence);
    drop(store.analysis_update_fence(sequence).unwrap());
    assert_eq!(
        timeline
            .get(&timeline.read_snapshot(), "source", "original")
            .unwrap(),
        Some(original)
    );
    assert!(timeline
        .get(&timeline.read_snapshot(), "source", "replacement")
        .unwrap()
        .is_none());
}

#[test]
fn native_parallel_ingestion_and_empty_replacement_invalidate_analysis_fence() {
    let (_root, store) = fixture();
    let timeline = TimelineRecordStore::from_source_store(store.clone());
    let sequence = store.analysis_update_sequence().unwrap();
    let mut records = Some(vec![event("native")]);
    let inserted = timeline
        .replace_by_parser_prefix_parallel(
            "source",
            "timeline.file_",
            "native-input",
            PersistMode::SyncAll,
            SegmentLimits::default_limits(),
            WriteSessionConfig::default(),
            &AtomicBool::new(false),
            || Ok::<_, std::io::Error>(records.take()),
        )
        .unwrap();
    assert_eq!(inserted.inserted_records, 1);
    rejects_prior_sequence(&store, sequence);
    let before_empty = store.analysis_update_sequence().unwrap();
    timeline
        .replace_by_parser_prefix_parallel(
            "source",
            "timeline.file_",
            "empty",
            PersistMode::SyncAll,
            SegmentLimits::default_limits(),
            WriteSessionConfig::default(),
            &AtomicBool::new(false),
            || Ok::<_, std::io::Error>(None),
        )
        .unwrap();
    rejects_prior_sequence(&store, before_empty);
    assert!(timeline
        .get(&timeline.read_snapshot(), "source", "native")
        .unwrap()
        .is_none());
}

#[test]
fn a_partially_written_native_session_cannot_reuse_analysis_after_a_later_failure() {
    let (_root, store) = fixture();
    let timeline = TimelineRecordStore::from_source_store(store.clone());
    timeline
        .upsert_batch(&[event("native")], PersistMode::SyncAll)
        .unwrap();
    let entry = timeline
        .read_snapshot()
        .range_keyset(
            KeyspaceName::TimelineRecords,
            ScanBounds::unbounded(),
            None,
            1,
        )
        .unwrap()
        .remove(0);
    let sequence = store.analysis_update_sequence().unwrap();
    let session = store
        .database()
        .begin_write_session(WriteSessionConfig::default())
        .unwrap();
    let mut input = Some(vec![entry]);
    session
        .run(
            &AtomicBool::new(false),
            || Ok(input.take()),
            |_| 0,
            |_, entries| {
                Ok(entries
                    .into_iter()
                    .map(|entry| WriteAction::Put {
                        keyspace: KeyspaceName::TimelineRecords,
                        key: entry.key,
                        value: entry.value,
                    })
                    .collect())
            },
        )
        .unwrap();
    assert!(timeline
        .get(&timeline.read_snapshot(), "source", "native")
        .unwrap()
        .is_some());
    assert!(matches!(
        store.analysis_update_fence(sequence),
        Err(FjallStorageError::WriteSessionBusy)
    ));
    assert!(session
        .run::<persistence_fjall::SnapshotEntry>(
            &AtomicBool::new(false),
            || Err(FjallStorageError::Cancelled),
            |_| 0,
            |_, _| Ok(Vec::new()),
        )
        .is_err());
    assert!(matches!(
        session.finish(),
        Err(FjallStorageError::WriteSessionFailed)
    ));
    assert!(matches!(
        store.analysis_update_sequence(),
        Err(FjallStorageError::WriteSessionFailed)
    ));
    assert!(matches!(
        store.analysis_update_fence(sequence),
        Err(FjallStorageError::WriteSessionFailed)
    ));
}

#[test]
fn analysis_fence_blocks_a_record_writer_until_publication_validation_releases_it() {
    let (_root, store) = fixture();
    let sequence = store.analysis_update_sequence().unwrap();
    let fence = store.analysis_update_fence(sequence).unwrap();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (finished_tx, finished_rx) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let writer = store.clone();
        scope.spawn(move || {
            started_tx.send(()).unwrap();
            ArtifactRecordStore::from_source_store(writer)
                .upsert_batch(&[artifact("after-fence")], PersistMode::SyncAll)
                .unwrap();
            finished_tx.send(()).unwrap();
        });
        started_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(matches!(
            finished_rx.recv_timeout(std::time::Duration::from_millis(100)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ));
        drop(fence);
        finished_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
    });
    rejects_prior_sequence(&store, sequence);
}
