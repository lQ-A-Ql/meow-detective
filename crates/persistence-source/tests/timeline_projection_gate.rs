use persistence_fjall::{
    timeline_projection_marker_envelope, KeyspaceName, PersistMode, TimelineProjectionState,
    TimelineProjectionStatePayload,
};
use persistence_source::runtime::{
    ReadOnlyStorageRuntime, ReadWriteStorageRuntime, StorageRuntimeError,
};

#[test]
fn missing_marker_and_deferred_state_both_block_reads() {
    let root = tempfile::tempdir().unwrap();
    {
        let rw = ReadWriteStorageRuntime::open(root.path()).unwrap();
        rw.source().snapshot();
    }
    let ro = ReadOnlyStorageRuntime::open(root.path()).unwrap();
    let reader = ro.source();
    let snapshot = reader.snapshot();
    assert!(reader
        .timeline_projection_state(&snapshot, "source-01")
        .unwrap()
        .is_none());
    assert!(reader
        .require_timeline_projection_complete(&snapshot, "source-01")
        .is_err());

    {
        let rw = ReadWriteStorageRuntime::open(root.path()).unwrap();
        let payload = TimelineProjectionStatePayload::new(
            TimelineProjectionState::Deferred,
            "identity-1",
            0,
            1_200_000_000,
            900_000_000,
            Some("TIMELINE_WORKSPACE_LIMIT".to_owned()),
        );
        rw.source()
            .timeline_projection_mark_deferred("source-01", &payload, PersistMode::SyncAll)
            .unwrap();
    }
    let ro = ReadOnlyStorageRuntime::open(root.path()).unwrap();
    let reader = ro.source();
    let snapshot = reader.snapshot();
    let state = reader
        .timeline_projection_state(&snapshot, "source-01")
        .unwrap()
        .unwrap();
    assert_eq!(state.status, TimelineProjectionState::Deferred);
    assert_eq!(state.reason.as_deref(), Some("TIMELINE_WORKSPACE_LIMIT"));
    assert_eq!(state.required_bytes, 1_200_000_000);
    assert_eq!(state.available_bytes, 900_000_000);

    let err = reader
        .require_timeline_projection_complete(&snapshot, "source-01")
        .unwrap_err();
    match err {
        StorageRuntimeError::TimelineProjectionNotReady {
            source_id,
            status,
            reason,
        } => {
            assert_eq!(source_id, "source-01");
            assert_eq!(status, "deferred");
            assert_eq!(reason.as_deref(), Some("TIMELINE_WORKSPACE_LIMIT"));
        }
        other => panic!("expected TimelineProjectionNotReady, got {other:?}"),
    }
}

#[test]
fn building_marker_blocks_reads_with_typed_not_ready() {
    let root = tempfile::tempdir().unwrap();
    {
        let rw = ReadWriteStorageRuntime::open(root.path()).unwrap();
        let payload = TimelineProjectionStatePayload::new(
            TimelineProjectionState::Building,
            "identity-2",
            0,
            0,
            0,
            None,
        );
        let (key, envelope) = timeline_projection_marker_envelope("source-02", &payload).unwrap();
        rw.source()
            .write_envelope(KeyspaceName::Meta, key, &envelope, PersistMode::SyncAll)
            .unwrap();
    }
    let ro = ReadOnlyStorageRuntime::open(root.path()).unwrap();
    let reader = ro.source();
    let snapshot = reader.snapshot();
    let state = reader
        .timeline_projection_state(&snapshot, "source-02")
        .unwrap()
        .unwrap();
    assert_eq!(state.status, TimelineProjectionState::Building);
    let err = reader
        .require_timeline_projection_complete(&snapshot, "source-02")
        .unwrap_err();
    match err {
        StorageRuntimeError::TimelineProjectionNotReady { status, .. } => {
            assert_eq!(status, "building");
        }
        other => panic!("expected TimelineProjectionNotReady, got {other:?}"),
    }
}

#[test]
fn shared_gate_accepts_complete_and_propagates_corrupt_markers() {
    let root = tempfile::tempdir().unwrap();
    let runtime = ReadWriteStorageRuntime::open(root.path()).unwrap();
    let source = runtime.source();
    let payload = TimelineProjectionStatePayload::new(
        TimelineProjectionState::Complete,
        "identity",
        1,
        0,
        0,
        None,
    );
    let (key, envelope) = timeline_projection_marker_envelope("source", &payload).unwrap();
    source
        .write_envelope(
            KeyspaceName::Meta,
            key.clone(),
            &envelope,
            PersistMode::SyncAll,
        )
        .unwrap();
    persistence_source::runtime::require_timeline_projection_complete(
        source.source_store(),
        &source.snapshot(),
        "source",
    )
    .unwrap();
    let reader = ReadOnlyStorageRuntime::open(root.path()).unwrap().source();
    reader
        .require_timeline_projection_complete(&reader.snapshot(), "source")
        .unwrap();
    let corrupt = persistence_fjall::VersionedEnvelope::new(
        "timeline_projection_complete",
        1,
        "marker",
        "source",
        1,
        b"{".to_vec(),
    );
    source
        .write_envelope(KeyspaceName::Meta, key, &corrupt, PersistMode::SyncAll)
        .unwrap();
    assert!(matches!(
        persistence_source::runtime::require_timeline_projection_complete(
            source.source_store(),
            &source.snapshot(),
            "source",
        ),
        Err(StorageRuntimeError::Source(_)),
    ));
    assert!(matches!(
        reader.require_timeline_projection_complete(&reader.snapshot(), "source"),
        Err(StorageRuntimeError::Source(_)),
    ));
}

#[test]
fn read_handle_gate_matches_writer_gate_without_an_artifact_directory() {
    use persistence_source::{
        runtime::{
            require_timeline_projection_complete, require_timeline_projection_complete_read,
        },
        store::{generation::open_store_default, SourceReadSnapshot, SourceStore},
    };

    fn outcome(result: Result<(), StorageRuntimeError>) -> (String, Option<String>) {
        match result {
            Ok(()) => ("complete".to_owned(), None),
            Err(StorageRuntimeError::TimelineProjectionNotReady {
                source_id,
                status,
                reason,
            }) => {
                assert_eq!(source_id, "source");
                (status, reason)
            }
            Err(error) => panic!("unexpected gate result: {error:?}"),
        }
    }

    fn compare(store: &SourceStore, snapshot: &SourceReadSnapshot) -> (String, Option<String>) {
        let handle = store.database().read_handle();
        let actual = outcome(require_timeline_projection_complete_read(
            &handle, snapshot, "source",
        ));
        assert_eq!(
            actual,
            outcome(require_timeline_projection_complete(
                store, snapshot, "source"
            ))
        );
        actual
    }

    let root = tempfile::tempdir().unwrap();
    let store = open_store_default(root.path().join("source.fjall")).unwrap();
    let absent = root.path().join("artifacts").join("objects");
    assert!(!absent.exists());
    let missing = store.database().read_snapshot();
    assert_eq!(
        compare(&store, &missing),
        (
            "missing".to_owned(),
            Some("timeline projection state is missing".to_owned())
        )
    );

    for state in [
        TimelineProjectionState::Building,
        TimelineProjectionState::Deferred,
        TimelineProjectionState::Complete,
    ] {
        let reason = (state == TimelineProjectionState::Deferred)
            .then(|| "TIMELINE_WORKSPACE_LIMIT".to_owned());
        let payload =
            TimelineProjectionStatePayload::new(state, "identity", 1, 10, 5, reason.clone());
        let (key, envelope) = timeline_projection_marker_envelope("source", &payload).unwrap();
        store
            .write_envelope(KeyspaceName::Meta, key, &envelope, PersistMode::SyncAll)
            .unwrap();
        let snapshot = store.database().read_snapshot();
        assert_eq!(
            compare(&store, &snapshot),
            (state.as_str().to_owned(), reason)
        );
    }

    let complete = store.database().read_snapshot();
    let corrupt = persistence_fjall::VersionedEnvelope::new(
        "timeline_projection_complete",
        1,
        "marker",
        "source",
        1,
        b"{".to_vec(),
    );
    let (key, _) = timeline_projection_marker_envelope(
        "source",
        &TimelineProjectionStatePayload::new(
            TimelineProjectionState::Complete,
            "identity",
            1,
            0,
            0,
            None,
        ),
    )
    .unwrap();
    store
        .write_envelope(KeyspaceName::Meta, key, &corrupt, PersistMode::SyncAll)
        .unwrap();
    let corrupt_snapshot = store.database().read_snapshot();
    let handle = store.database().read_handle();
    for result in [
        require_timeline_projection_complete(&store, &corrupt_snapshot, "source"),
        require_timeline_projection_complete_read(&handle, &corrupt_snapshot, "source"),
    ] {
        assert!(matches!(result, Err(StorageRuntimeError::Source(_))));
    }
    assert_eq!(compare(&store, &complete), ("complete".to_owned(), None));
    assert_eq!(compare(&store, &missing).0, "missing");
    assert!(!absent.exists());
}
