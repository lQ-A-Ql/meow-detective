use persistence_fjall::{
    decode_key, encode_key, publish_build, scan_recovery_consistency, seal_build, verify_sealed,
    BatchReceiptState, DatabaseConfig, FjallStorageError, KeyPart, KeyspaceName, PersistMode,
    RecoveryScan, RecoveryState, ScanBounds, ScanDirection, SourceBuild, SourceBuildLayout,
    SourceDatabase, SourceStore, VersionedEnvelope, WriteAction,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Payload {
    value: String,
}

#[test]
fn key_codec_preserves_length_prefixed_parts_and_order() {
    let key = encode_key(
        "file",
        &[
            KeyPart::Text("a/b".to_owned()),
            KeyPart::U64(9),
            KeyPart::InverseU64(4),
        ],
    )
    .unwrap();
    let decoded = decode_key(&key).unwrap();
    assert_eq!(decoded.0, "file");
    assert_eq!(
        decoded.1,
        vec![
            KeyPart::Bytes(b"a/b".to_vec()),
            KeyPart::U64(9),
            KeyPart::InverseU64(4)
        ]
    );
}

#[test]
fn envelope_round_trips_payload_and_rejects_the_previous_format() {
    let payload = Payload {
        value: "evidence".to_owned(),
    };
    let envelope =
        VersionedEnvelope::from_serializable("file", 1, "record", "source", 7, &payload).unwrap();
    let bytes = envelope.encode().unwrap();
    let decoded = VersionedEnvelope::decode(&bytes).unwrap();
    assert_eq!(decoded.decode_payload::<Payload>().unwrap(), payload);
    let mut previous_format = bytes;
    previous_format[0] = 1;
    previous_format.extend_from_slice(&persistence_fjall::digest(&envelope.payload));
    assert!(matches!(
        VersionedEnvelope::decode(&previous_format),
        Err(FjallStorageError::UnsupportedEnvelopeVersion(1))
    ));
}

#[test]
fn envelope_binary_payload_preserves_its_exact_bytes() {
    let payload = vec![0, 127, 128, 255];
    let envelope = VersionedEnvelope::new("k", 1, "r", "s", 7, payload.clone());
    let mut expected = vec![2, 1, b'k', 1, 1, b'r', 1, b's', 7, 4];
    expected.extend_from_slice(&payload);
    assert_eq!(envelope.encode().unwrap(), expected);
    assert_eq!(VersionedEnvelope::decode(&expected).unwrap(), envelope);
}

#[test]
fn database_commits_across_keyspaces_and_reopens() {
    let directory = tempfile::tempdir().unwrap();
    let database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    let actions = vec![
        WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key: b"revision".to_vec(),
            value: b"1".to_vec(),
        },
        WriteAction::Put {
            keyspace: KeyspaceName::Batches,
            key: b"batch".to_vec(),
            value: b"done".to_vec(),
        },
    ];
    let receipt = database
        .write_batch(&actions, PersistMode::SyncData)
        .unwrap();
    assert_eq!(receipt.operation_count, 2);
    assert!(receipt.batch_digest.iter().any(|byte| *byte != 0));
    let snapshot = database.read_snapshot();
    assert_eq!(
        snapshot.get(KeyspaceName::Meta, b"revision").unwrap(),
        Some(b"1".to_vec())
    );
    assert_eq!(
        snapshot.get(KeyspaceName::Batches, b"batch").unwrap(),
        Some(b"done".to_vec())
    );
    let receipt_key = [b"batch/".as_slice(), receipt.batch_digest.as_slice()].concat();
    assert_eq!(
        snapshot.get(KeyspaceName::Batches, &receipt_key).unwrap(),
        Some(2usize.to_be_bytes().to_vec())
    );
    assert_eq!(
        database.batch_receipt_state(&receipt).unwrap(),
        BatchReceiptState::Present { operation_count: 2 }
    );
    drop(snapshot);
    drop(database);
    let reopened = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    assert_eq!(
        reopened
            .read_snapshot()
            .get(KeyspaceName::Batches, b"batch")
            .unwrap(),
        Some(b"done".to_vec())
    );
}

#[test]
fn recovery_scan_reports_batch_receipt_and_sealed_state() {
    let directory = tempfile::tempdir().unwrap();
    let layout = SourceBuildLayout::new(directory.path(), "source-1", "attempt-1").unwrap();
    let build = SourceBuild::create(layout.clone()).unwrap();
    build.write_file("record", b"same").unwrap();
    let database = SourceDatabase::open(layout.build_path(), DatabaseConfig::default()).unwrap();
    let receipt = database
        .write_batch(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: b"ready".to_vec(),
                value: b"yes".to_vec(),
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    drop(database);
    seal_build(layout.build_path()).unwrap();
    let report = scan_recovery_consistency(RecoveryScan {
        build_path: &layout.build_path(),
        published_path: &layout.published_path(),
        batch_receipt: BatchReceiptState::Present {
            operation_count: receipt.operation_count,
        },
    })
    .unwrap();
    assert_eq!(report.state, RecoveryState::Sealed);
    assert_eq!(
        report.batch_receipt,
        BatchReceiptState::Present { operation_count: 1 }
    );
}

#[test]
fn recovery_scan_reports_missing_manifest_and_receipt() {
    let directory = tempfile::tempdir().unwrap();
    let layout = SourceBuildLayout::new(directory.path(), "source-1", "attempt-1").unwrap();
    let build = SourceBuild::create(layout.clone()).unwrap();
    build.write_file("record", b"same").unwrap();
    seal_build(layout.build_path()).unwrap();
    std::fs::remove_file(layout.build_path().join(persistence_fjall::MANIFEST_FILE)).unwrap();
    let report = scan_recovery_consistency(RecoveryScan {
        build_path: &layout.build_path(),
        published_path: &layout.published_path(),
        batch_receipt: BatchReceiptState::Missing,
    })
    .unwrap();
    assert_eq!(report.state, RecoveryState::MissingManifest);
    assert_eq!(report.batch_receipt, BatchReceiptState::Missing);
}

#[test]
fn recovery_scan_reports_publish_conflict() {
    let directory = tempfile::tempdir().unwrap();
    let first_layout = SourceBuildLayout::new(directory.path(), "source-1", "attempt-1").unwrap();
    let first = SourceBuild::create(first_layout.clone()).unwrap();
    first.write_file("record", b"first").unwrap();
    first.seal_and_publish().unwrap();

    let second_layout = SourceBuildLayout::new(directory.path(), "source-1", "attempt-2").unwrap();
    let second = SourceBuild::create(second_layout.clone()).unwrap();
    second.write_file("record", b"second").unwrap();
    let receipt = {
        let mut second = second;
        let database = second.open_database(DatabaseConfig::default()).unwrap();
        let receipt = database
            .write_batch(
                &[WriteAction::Put {
                    keyspace: KeyspaceName::Meta,
                    key: b"ready".to_vec(),
                    value: b"yes".to_vec(),
                }],
                PersistMode::SyncAll,
            )
            .unwrap();
        database.persist(PersistMode::SyncAll).unwrap();
        receipt
    };
    seal_build(second_layout.build_path()).unwrap();
    let report = scan_recovery_consistency(RecoveryScan {
        build_path: &second_layout.build_path(),
        published_path: &second_layout.published_path(),
        batch_receipt: BatchReceiptState::Present {
            operation_count: receipt.operation_count,
        },
    })
    .unwrap();
    assert_eq!(report.state, RecoveryState::PublishConflict);
}

#[test]
fn shared_source_lifetime_includes_repository_clones_and_snapshots() {
    let directory = tempfile::tempdir().unwrap();
    let owner =
        persistence_fjall::open_shared_source_store(directory.path(), DatabaseConfig::default())
            .unwrap();
    let repository = persistence_fjall::ArtifactRecordStore::from_source_store((*owner).clone());
    let snapshot = repository.read_snapshot();
    assert!(!owner.is_exclusively_owned());
    drop(owner);
    let reopened =
        persistence_fjall::open_shared_source_store(directory.path(), DatabaseConfig::default())
            .unwrap();
    assert!(!reopened.is_exclusively_owned());
    drop(repository);
    drop(reopened);
    let snapshot_owner =
        persistence_fjall::open_shared_source_store(directory.path(), DatabaseConfig::default())
            .unwrap();
    assert!(!snapshot_owner.is_exclusively_owned());
    drop(snapshot);
    assert!(snapshot_owner.is_exclusively_owned());
    drop(snapshot_owner);
    let exclusive = SourceStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    assert!(exclusive.is_exclusively_owned());
}

#[test]
fn second_open_is_reported_as_storage_locked() {
    let directory = tempfile::tempdir().unwrap();
    let _database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    let error = match SourceDatabase::open(directory.path(), DatabaseConfig::default()) {
        Ok(_) => panic!("second database handle unexpectedly opened"),
        Err(error) => error,
    };
    assert!(matches!(error, FjallStorageError::StorageLocked { .. }));
}

#[test]
fn source_store_writes_and_reads_envelope() {
    let directory = tempfile::tempdir().unwrap();
    let store = SourceStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    let envelope = VersionedEnvelope::new("artifact", 1, "id", "source", 1, b"payload".to_vec());
    store
        .write_envelope(
            KeyspaceName::ArtifactRecords,
            b"id".to_vec(),
            &envelope,
            PersistMode::SyncAll,
        )
        .unwrap();
    let snapshot = store.database().read_snapshot();
    assert_eq!(
        store
            .read_envelope(&snapshot, KeyspaceName::ArtifactRecords, b"id")
            .unwrap(),
        Some(envelope)
    );
}

#[test]
fn source_build_seals_and_publishes_after_sync_all() {
    let directory = tempfile::tempdir().unwrap();
    let layout = SourceBuildLayout::new(directory.path(), "source-1", "attempt-1").unwrap();
    let mut build = SourceBuild::create(layout.clone()).unwrap();
    build.write_file("records/data.bin", b"record").unwrap();
    build
        .open_database(DatabaseConfig::default())
        .unwrap()
        .write_batch(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: b"ready".to_vec(),
                value: b"yes".to_vec(),
            }],
            PersistMode::SyncData,
        )
        .unwrap();
    let receipt = build.seal_and_publish().unwrap();
    assert!(!receipt.reused);
    assert_eq!(
        verify_sealed(&receipt.path).unwrap(),
        receipt.manifest_digest
    );
    assert!(layout.published_path().is_dir());
    assert!(!layout.build_path().exists());
}

#[test]
fn repeated_publish_reuses_matching_published_source() {
    let directory = tempfile::tempdir().unwrap();
    let first_layout = SourceBuildLayout::new(directory.path(), "source-1", "attempt-1").unwrap();
    let first = SourceBuild::create(first_layout.clone()).unwrap();
    first.write_file("record", b"same").unwrap();
    let first_receipt = first.seal_and_publish().unwrap();

    let second_layout = SourceBuildLayout::new(directory.path(), "source-1", "attempt-2").unwrap();
    let second = SourceBuild::create(second_layout).unwrap();
    second.write_file("record", b"same").unwrap();
    let second_receipt = second.seal_and_publish().unwrap();
    assert!(second_receipt.reused);
    assert_eq!(
        first_receipt.manifest_digest,
        second_receipt.manifest_digest
    );
}

#[test]
fn missing_seal_is_rejected() {
    let directory = tempfile::tempdir().unwrap();
    let layout = SourceBuildLayout::new(directory.path(), "source-1", "attempt-1").unwrap();
    std::fs::create_dir_all(layout.build_path()).unwrap();
    std::fs::write(layout.build_path().join("record"), b"data").unwrap();
    std::fs::write(
        layout.build_path().join(persistence_fjall::MANIFEST_FILE),
        "placeholder",
    )
    .unwrap();
    assert!(matches!(
        publish_build(layout.build_path(), layout.published_path()),
        Err(FjallStorageError::MissingSeal(_))
    ));
    assert!(!layout.published_path().exists());
}

#[test]
fn case_source_layout_uses_dedicated_source_directory_and_stable_names() {
    let directory = tempfile::tempdir().unwrap();
    let layout =
        SourceBuildLayout::for_case_source(directory.path(), "source-1", "attempt-1").unwrap();
    assert_eq!(
        layout.build_path(),
        directory
            .path()
            .join("sources")
            .join("source-1")
            .join("source.fjall.build.attempt-1")
    );
    assert_eq!(
        layout.published_path(),
        directory
            .path()
            .join("sources")
            .join("source-1")
            .join("source.fjall")
    );
}

#[test]
fn snapshot_prefix_and_range_return_ordered_copies() {
    let directory = tempfile::tempdir().unwrap();
    let database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    let actions = [
        (b"file/a".to_vec(), b"a".to_vec()),
        (b"file/b".to_vec(), b"b".to_vec()),
        (b"file/c".to_vec(), b"c".to_vec()),
        (b"other/a".to_vec(), b"x".to_vec()),
    ]
    .into_iter()
    .map(|(key, value)| WriteAction::Put {
        keyspace: KeyspaceName::CatalogRecords,
        key,
        value,
    })
    .collect::<Vec<_>>();
    database
        .write_batch(&actions, PersistMode::SyncData)
        .unwrap();
    let snapshot = database.read_snapshot();
    let forward = snapshot
        .prefix(
            KeyspaceName::CatalogRecords,
            b"file/",
            ScanDirection::Forward,
        )
        .unwrap();
    assert_eq!(
        forward
            .iter()
            .map(|entry| entry.key.as_slice())
            .collect::<Vec<_>>(),
        vec![
            b"file/a".as_slice(),
            b"file/b".as_slice(),
            b"file/c".as_slice()
        ]
    );
    let reverse = snapshot
        .prefix(
            KeyspaceName::CatalogRecords,
            b"file/",
            ScanDirection::Reverse,
        )
        .unwrap();
    assert_eq!(reverse[0].key, b"file/c");
    let bounded = snapshot
        .range(
            KeyspaceName::CatalogRecords,
            ScanBounds::inclusive(b"file/b", b"file/c"),
            ScanDirection::Forward,
        )
        .unwrap();
    assert_eq!(
        bounded
            .iter()
            .map(|entry| entry.key.as_slice())
            .collect::<Vec<_>>(),
        vec![b"file/b".as_slice(), b"file/c".as_slice()]
    );
}

#[test]
fn keyset_cursor_is_exclusive_and_supports_both_directions() {
    let directory = tempfile::tempdir().unwrap();
    let database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    let actions = [b"item/1", b"item/2", b"item/3", b"item/4"]
        .into_iter()
        .map(|key| WriteAction::Put {
            keyspace: KeyspaceName::CatalogRecords,
            key: key.to_vec(),
            value: key.to_vec(),
        })
        .collect::<Vec<_>>();
    database
        .write_batch(&actions, PersistMode::SyncData)
        .unwrap();
    let snapshot = database.read_snapshot();
    let page = snapshot
        .keyset(
            KeyspaceName::CatalogRecords,
            b"item/",
            Some(b"item/1"),
            ScanDirection::Forward,
            2,
        )
        .unwrap();
    assert_eq!(page[0].key, b"item/2");
    assert_eq!(page[1].key, b"item/3");
    let reverse = snapshot
        .keyset(
            KeyspaceName::CatalogRecords,
            b"item/",
            Some(b"item/4"),
            ScanDirection::Reverse,
            2,
        )
        .unwrap();
    assert_eq!(reverse[0].key, b"item/3");
    assert_eq!(reverse[1].key, b"item/2");
}

#[test]
fn keyset_cursor_must_belong_to_the_requested_prefix() {
    let directory = tempfile::tempdir().unwrap();
    let database = SourceDatabase::open(directory.path(), DatabaseConfig::default()).unwrap();
    database
        .write_batch(
            &[WriteAction::Put {
                keyspace: KeyspaceName::CatalogRecords,
                key: b"item/1".to_vec(),
                value: b"item/1".to_vec(),
            }],
            PersistMode::SyncData,
        )
        .unwrap();
    let snapshot = database.read_snapshot();
    assert!(snapshot
        .keyset(
            KeyspaceName::CatalogRecords,
            b"other/",
            Some(b"item/1"),
            ScanDirection::Forward,
            1,
        )
        .is_err());
}

#[test]
fn drained_independent_batch_matches_borrowed_and_reuses_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let db = SourceDatabase::open(dir.path(), DatabaseConfig::default()).unwrap();
    let before = db.read_snapshot();
    let mut actions = Vec::with_capacity(16);
    actions.push(WriteAction::Put {
        keyspace: KeyspaceName::Meta,
        key: b"archive/10".to_vec(),
        value: b"payload".to_vec(),
    });
    actions.push(WriteAction::Delete {
        keyspace: KeyspaceName::Meta,
        key: b"archive/9".to_vec(),
    });
    let borrowed = db
        .write_batch_independent(&actions, PersistMode::Buffer)
        .unwrap();
    let capacity = actions.capacity();
    let owned = db
        .drain_write_batch_independent(&mut actions, PersistMode::Buffer)
        .unwrap();
    assert!(actions.is_empty());
    assert_eq!(actions.capacity(), capacity);
    assert_eq!(owned.operation_count, borrowed.operation_count);
    assert_eq!(owned.batch_digest, borrowed.batch_digest);
    assert!(before
        .get(KeyspaceName::Meta, b"archive/10")
        .unwrap()
        .is_none());
    let after = db.read_snapshot();
    assert_eq!(
        after.get(KeyspaceName::Meta, b"archive/10").unwrap(),
        Some(b"payload".to_vec()),
    );
    assert_eq!(
        db.batch_receipt_state(&owned).unwrap(),
        BatchReceiptState::Present { operation_count: 2 },
    );
    let mut catalog = vec![WriteAction::Put {
        keyspace: KeyspaceName::CatalogRecords,
        key: b"catalog".to_vec(),
        value: b"entry".to_vec(),
    }];
    assert!(db
        .drain_write_batch_independent(&mut catalog, PersistMode::Buffer)
        .is_err());
    assert_eq!(catalog.len(), 1);
}

#[test]
fn drained_batch_matches_borrowed_batch_and_reuses_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let db = SourceDatabase::open(dir.path(), DatabaseConfig::default()).unwrap();
    let mut actions = Vec::with_capacity(16);
    actions.push(WriteAction::Put {
        keyspace: KeyspaceName::Meta,
        key: b"archive/42".to_vec(),
        value: b"record".to_vec(),
    });
    actions.push(WriteAction::Delete {
        keyspace: KeyspaceName::Meta,
        key: b"archive/41".to_vec(),
    });
    let borrowed = db.write_batch(&actions, PersistMode::Buffer).unwrap();
    let capacity = actions.capacity();
    let owned = db
        .drain_write_batch(&mut actions, PersistMode::Buffer)
        .unwrap();
    assert!(actions.is_empty());
    assert_eq!(actions.capacity(), capacity);
    assert_eq!(owned.operation_count, borrowed.operation_count);
    assert_eq!(owned.batch_digest, borrowed.batch_digest);
    assert_eq!(
        db.read_snapshot()
            .get(KeyspaceName::Meta, b"archive/42")
            .unwrap(),
        Some(b"record".to_vec()),
    );
}

#[test]
fn streaming_prefix_matches_paginated_order_after_exclusive_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let db = SourceDatabase::open(dir.path(), DatabaseConfig::default()).unwrap();
    let mut actions = (0..4099_u32)
        .map(|i| WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key: [b"record/".as_slice(), &i.to_be_bytes()].concat(),
            value: i.to_le_bytes().to_vec(),
        })
        .collect::<Vec<_>>();
    actions.push(WriteAction::Put {
        keyspace: KeyspaceName::Meta,
        key: b"records/other".to_vec(),
        value: vec![1],
    });
    db.write_batch(&actions, PersistMode::Buffer).unwrap();
    let snapshot = db.read_snapshot();
    let cursor = [b"record/".as_slice(), &2_u32.to_be_bytes()].concat();
    let mut paged = Vec::new();
    let mut after = Some(cursor.clone());
    loop {
        let page = snapshot
            .keyset_bounded(
                KeyspaceName::Meta,
                b"record/",
                after.as_deref(),
                ScanDirection::Forward,
                2048,
                24 * 1024,
            )
            .unwrap();
        paged.extend(
            page.entries
                .into_iter()
                .map(|entry| (entry.key, entry.value)),
        );
        after = page.next_cursor;
        if after.is_none() {
            break;
        }
    }
    let mut streamed = Vec::new();
    snapshot
        .visit_prefix_from(
            KeyspaceName::Meta,
            b"record/",
            Some(&cursor),
            |error| error,
            |key, value| {
                streamed.push((key.to_vec(), value.to_vec()));
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(streamed.len(), 4096);
    assert_eq!(streamed, paged);
    let mut visited = 0;
    let stopped = snapshot.visit_prefix_from(
        KeyspaceName::Meta,
        b"record/",
        None,
        |_| "storage error",
        |_, _| {
            visited += 1;
            Err("stop")
        },
    );
    assert_eq!(visited, 1);
    assert_eq!(stopped, Err("stop"));
}
