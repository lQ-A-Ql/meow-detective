use persistence_fjall::{
    clone_verified_generation_with_control, instrumentation, seal_source_generation_with_control,
    verify_source_generation_with_control, CatalogEntryType, CatalogRecordStore, DatabaseConfig,
    FileEntryRecord, FjallStorageError, KeyspaceName, PersistMode, SourceStore, WriteAction,
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

fn record(index: usize) -> FileEntryRecord {
    FileEntryRecord {
        id: format!("file-{index:05}"),
        parent_id: None,
        data_source_id: "source".into(),
        path: format!("/data/{index}.txt"),
        name: format!("{index}.txt"),
        entry_type: CatalogEntryType::File,
        size: Some(17),
        ext: Some("txt".into()),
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
        partition_index: Some(0),
        unix_mode: None,
    }
}

fn source(count: usize) -> (tempfile::TempDir, SourceStore) {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../output/repair-2026-11-13/analysis/tests");
    std::fs::create_dir_all(&directory).unwrap();
    let root = tempfile::tempdir_in(directory).unwrap();
    let source = SourceStore::open(root.path().join("source"), DatabaseConfig::default()).unwrap();
    CatalogRecordStore::from_source_store(source.clone())
        .upsert_batch(
            &(0..count).map(record).collect::<Vec<_>>(),
            PersistMode::SyncAll,
        )
        .unwrap();
    let receipt = source
        .write_raw(
            KeyspaceName::Meta,
            b"fixture".to_vec(),
            count.to_be_bytes().to_vec(),
            PersistMode::SyncAll,
        )
        .unwrap();
    seal_source_generation_with_control(
        &source,
        "source",
        "original",
        &hex::encode(receipt.batch_digest),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    (root, source)
}

#[test]
fn verified_clone_reuses_catalog_without_copying_or_rescanning_immutable_records() {
    let (root, source) = source(5_000);
    let cancel = AtomicBool::new(false);
    let expected =
        verify_source_generation_with_control(&source, "source", &cancel, |_, _| {}).unwrap();
    persistence_fjall::pin_verified_immutable_catalog(&source, "source", &cancel).unwrap();
    instrumentation::enable();
    instrumentation::reset();
    let mut copied = 0;
    let (target, verified) = clone_verified_generation_with_control(
        &source,
        &source.database().read_snapshot(),
        "source",
        root.path().join("copy"),
        DatabaseConfig::default(),
        &cancel,
        |progress| copied = progress.records_copied,
    )
    .unwrap();
    assert!(copied < 64);
    assert_eq!(instrumentation::snapshot().scan_entries, copied);
    target
        .write_raw(
            KeyspaceName::Meta,
            b"derived".to_vec(),
            b"value".to_vec(),
            PersistMode::Buffer,
        )
        .unwrap();
    let reads = instrumentation::snapshot().scan_entries;
    verified.seal(&target, "analysis-copy", &cancel).unwrap();
    assert_eq!(instrumentation::snapshot().scan_entries, reads);
    let actual =
        verify_source_generation_with_control(&target, "source", &cancel, |_, _| {}).unwrap();
    assert_eq!(actual.immutable_data_digest, expected.immutable_data_digest);

    // Compare the streamed digest against a separate ordered snapshot scan.
    let snapshot = target.database().read_snapshot();
    let mut hasher = blake3::Hasher::new();
    for space in [
        KeyspaceName::CatalogRecords,
        KeyspaceName::CatalogIndexes,
        KeyspaceName::PartitionRecords,
        KeyspaceName::PartitionIndexes,
    ] {
        let name = space.as_str().as_bytes();
        hasher.update(&(name.len() as u64).to_be_bytes());
        hasher.update(name);
        for entry in snapshot
            .scan_prefix(space, b"", persistence_fjall::ScanDirection::Forward)
            .unwrap()
        {
            hasher.update(&(entry.key.len() as u64).to_be_bytes());
            hasher.update(&entry.key);
            hasher.update(&(entry.value.len() as u64).to_be_bytes());
            hasher.update(&entry.value);
        }
    }
    assert_eq!(
        actual.immutable_data_digest,
        hasher.finalize().to_hex().to_string()
    );
}

#[test]
fn catalog_digest_reads_each_record_once_across_byte_boundaries() {
    let (root, _fixture) = source(1);
    let path = root.path().join("digest-byte-boundary");
    let cancel = AtomicBool::new(false);
    let source = SourceStore::open(&path, DatabaseConfig::default()).unwrap();
    let payload_bytes = 5 * 1024 * 1024;
    for index in 0..3u8 {
        source
            .write_raw(
                KeyspaceName::PartitionRecords,
                vec![index],
                vec![index; payload_bytes],
                PersistMode::Buffer,
            )
            .unwrap();
    }
    seal_source_generation_with_control(
        &source,
        "source",
        "byte-boundary",
        &"00".repeat(32),
        &cancel,
        |_, _| {},
    )
    .unwrap();
    drop(source);
    let reopened = SourceStore::open(&path, DatabaseConfig::default()).unwrap();
    instrumentation::enable();
    instrumentation::reset();
    let verified =
        persistence_fjall::pin_verified_immutable_catalog(&reopened, "source", &cancel).unwrap();
    let first = instrumentation::snapshot();
    let mut sequential = blake3::Hasher::new();
    for space in [
        KeyspaceName::CatalogRecords,
        KeyspaceName::CatalogIndexes,
        KeyspaceName::PartitionRecords,
        KeyspaceName::PartitionIndexes,
    ] {
        let name = space.as_str().as_bytes();
        sequential.update(&(name.len() as u64).to_be_bytes());
        sequential.update(name);
        if space == KeyspaceName::PartitionRecords {
            for index in 0..3u8 {
                sequential.update(&1u64.to_be_bytes());
                sequential.update(&[index]);
                sequential.update(&(payload_bytes as u64).to_be_bytes());
                sequential.update(&vec![index; payload_bytes]);
            }
        }
    }
    assert_eq!(
        verified.immutable_data_digest,
        sequential.finalize().to_hex().to_string()
    );
    assert_eq!(first.scan_entries, 3);
    assert_eq!(first.bytes_read, 3 * (payload_bytes as u64 + 1));
    assert_eq!(
        persistence_fjall::pin_verified_immutable_catalog(&reopened, "source", &cancel).unwrap(),
        verified
    );
    assert_eq!(instrumentation::snapshot().scan_entries, 3);
    seal_source_generation_with_control(
        &reopened,
        "source",
        "byte-boundary",
        &"00".repeat(32),
        &cancel,
        |_, _| {},
    )
    .unwrap();
    assert_eq!(instrumentation::snapshot().scan_entries, 3);
}

#[test]
fn verified_clone_preserves_the_supplied_snapshot_after_mutable_source_changes() {
    let (root, source) = source(2);
    let spaces = [
        KeyspaceName::ArtifactRecords,
        KeyspaceName::TimelineRecords,
        KeyspaceName::ParserRecords,
        KeyspaceName::Meta,
    ];
    for space in spaces {
        source
            .write_raw(
                space,
                b"item".to_vec(),
                b"before".to_vec(),
                PersistMode::Buffer,
            )
            .unwrap();
        source
            .write_raw(
                space,
                b"retained".to_vec(),
                b"old".to_vec(),
                PersistMode::Buffer,
            )
            .unwrap();
    }
    let snapshot = source.database().read_snapshot();
    for space in spaces {
        source
            .database()
            .write_batch(
                &[
                    WriteAction::Put {
                        keyspace: space,
                        key: b"item".to_vec(),
                        value: b"after".to_vec(),
                    },
                    WriteAction::Put {
                        keyspace: space,
                        key: b"new".to_vec(),
                        value: b"later".to_vec(),
                    },
                    WriteAction::Delete {
                        keyspace: space,
                        key: b"retained".to_vec(),
                    },
                ],
                PersistMode::SyncAll,
            )
            .unwrap();
    }
    let cancel = AtomicBool::new(false);
    let (target, verified) = clone_verified_generation_with_control(
        &source,
        &snapshot,
        "source",
        root.path().join("snapshot-copy"),
        DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    verified.seal(&target, "snapshot-copy", &cancel).unwrap();
    let copied = target.database().read_snapshot();
    let latest = source.database().read_snapshot();
    for space in spaces {
        assert_eq!(
            copied.get(space, b"item").unwrap(),
            Some(b"before".to_vec())
        );
        assert_eq!(
            copied.get(space, b"retained").unwrap(),
            Some(b"old".to_vec())
        );
        assert_eq!(copied.get(space, b"new").unwrap(), None);
        assert_eq!(latest.get(space, b"item").unwrap(), Some(b"after".to_vec()));
        assert_eq!(latest.get(space, b"retained").unwrap(), None);
        assert_eq!(latest.get(space, b"new").unwrap(), Some(b"later".to_vec()));
    }
    verify_source_generation_with_control(&target, "source", &cancel, |_, _| {}).unwrap();
}

#[test]
fn verified_clone_rejects_a_snapshot_from_another_source_before_creating_the_target() {
    let (root, source) = source(1);
    let (_other_root, other) = self::source(1);
    let foreign = other.database().read_snapshot();
    let path = root.path().join("foreign-snapshot");
    let result = clone_verified_generation_with_control(
        &source,
        &foreign,
        "source",
        &path,
        DatabaseConfig::default(),
        &AtomicBool::new(false),
        |_| panic!("foreign snapshot cannot begin copying"),
    );
    assert!(matches!(result, Err(FjallStorageError::InvalidEnvelope(_))));
    assert!(!path.exists());
}

#[test]
fn verified_clone_rejects_an_old_snapshot_after_its_catalog_is_replaced() {
    let (root, source) = source(1);
    let snapshot = source.database().read_snapshot();
    let mut changed = record(0);
    changed.path = "/changed.txt".into();
    drop(source);
    let source = SourceStore::open(root.path().join("replacement"), Default::default()).unwrap();
    let catalog = CatalogRecordStore::from_source_store(source.clone());
    catalog
        .upsert_batch(std::slice::from_ref(&changed), PersistMode::SyncAll)
        .unwrap();
    persistence_fjall::replace_source_generation(
        &source,
        "source",
        "catalog-replacement",
        &"a".repeat(64),
    )
    .unwrap();
    assert_eq!(
        catalog.get(&snapshot, "source", "file-00000").unwrap(),
        Some(record(0))
    );
    assert_eq!(
        catalog
            .get(&catalog.read_snapshot(), "source", "file-00000")
            .unwrap(),
        Some(changed)
    );
    let path = root.path().join("replaced-catalog-snapshot");
    let result = clone_verified_generation_with_control(
        &source,
        &snapshot,
        "source",
        &path,
        DatabaseConfig::default(),
        &AtomicBool::new(false),
        |_| panic!("changed catalog snapshot cannot begin copying"),
    );
    assert!(matches!(result, Err(FjallStorageError::InvalidEnvelope(_))));
    assert!(!path.exists());
}

#[test]
fn verified_receipt_rejects_another_target_and_changed_immutable_records() {
    let (root, source) = source(1);
    let cancel = AtomicBool::new(false);
    let (target, verified) = clone_verified_generation_with_control(
        &source,
        &source.database().read_snapshot(),
        "source",
        root.path().join("copy"),
        DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    let unrelated =
        SourceStore::open(root.path().join("unrelated"), DatabaseConfig::default()).unwrap();
    assert!(matches!(
        verified.seal(&unrelated, "wrong-target", &cancel),
        Err(FjallStorageError::InvalidEnvelope(_))
    ));
    drop(target);
    let (target, verified) = clone_verified_generation_with_control(
        &source,
        &source.database().read_snapshot(),
        "source",
        root.path().join("second-copy"),
        DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    let mut changed = record(0);
    changed.path = "/changed.txt".into();
    assert!(CatalogRecordStore::from_source_store(target.clone())
        .upsert(&changed, PersistMode::Buffer)
        .is_err());
    verified.seal(&target, "unchanged-target", &cancel).unwrap();
}

#[test]
fn corrupt_source_and_mid_copy_cancellation_never_get_a_sealed_target() {
    let (root, source) = source(5_000);
    let cancel = AtomicBool::new(false);
    let result = clone_verified_generation_with_control(
        &source,
        &source.database().read_snapshot(),
        "source",
        root.path().join("cancelled"),
        DatabaseConfig::default(),
        &cancel,
        |progress| {
            if progress.records_copied > 0 {
                cancel.store(true, Ordering::Release);
            }
        },
    );
    assert!(matches!(result, Err(FjallStorageError::Cancelled)));
    assert!(!root
        .path()
        .join("cancelled/source-generation.seal")
        .exists());
    verify_source_generation_with_control(&source, "source", &AtomicBool::new(false), |_, _| {})
        .unwrap();
    let (corrupt_root, corrupt_source) = self::source(1);
    let manifest = corrupt_source
        .database()
        .path()
        .join(persistence_fjall::SOURCE_GENERATION_MANIFEST_FILE);
    let mut document: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    document["immutable_data_digest"] = serde_json::Value::String("f".repeat(64));
    std::fs::write(&manifest, serde_json::to_vec(&document).unwrap()).unwrap();
    drop(corrupt_source);
    let corrupt_source = SourceStore::open(
        corrupt_root.path().join("source"),
        DatabaseConfig::default(),
    )
    .unwrap();
    assert!(matches!(
        clone_verified_generation_with_control(
            &corrupt_source,
            &corrupt_source.database().read_snapshot(),
            "source",
            corrupt_root.path().join("corrupt"),
            DatabaseConfig::default(),
            &AtomicBool::new(false),
            |_| {}
        ),
        Err(FjallStorageError::ManifestDigestMismatch { .. })
    ));
    assert!(!corrupt_root
        .path()
        .join("corrupt/source-generation.seal")
        .exists());
}

#[test]
fn linked_generation_reopens_after_all_handles_close_and_flattens_intermediate_generations() {
    let (root, source) = source(3);
    let cancel = AtomicBool::new(false);
    let middle_path = root.path().join("middle");
    let final_path = root.path().join("final");
    let base_path = source.database().path().to_owned();
    let (middle, seal) = clone_verified_generation_with_control(
        &source,
        &source.database().read_snapshot(),
        "source",
        &middle_path,
        DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    seal.seal(&middle, "middle", &cancel).unwrap();
    let (last, seal) = clone_verified_generation_with_control(
        &middle,
        &middle.database().read_snapshot(),
        "source",
        &final_path,
        DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    seal.seal(&last, "final", &cancel).unwrap();
    assert_eq!(
        persistence_fjall::source_generation_catalog_path(&final_path).unwrap(),
        Some(base_path)
    );
    drop(last);
    drop(middle);
    drop(source);
    std::fs::remove_dir_all(&middle_path).unwrap();
    let reopened = SourceStore::open(&final_path, DatabaseConfig::default()).unwrap();
    let catalog = CatalogRecordStore::from_source_store(reopened.clone());
    assert_eq!(
        catalog
            .get(&catalog.read_snapshot(), "source", "file-00002")
            .unwrap(),
        Some(record(2))
    );
    verify_source_generation_with_control(&reopened, "source", &cancel, |_, _| {}).unwrap();
}

#[test]
fn linked_generation_rejects_catalog_references_outside_its_source_directory() {
    let (root, source) = source(1);
    let cancel = AtomicBool::new(false);
    let path = root.path().join("target");
    let (target, seal) = clone_verified_generation_with_control(
        &source,
        &source.database().read_snapshot(),
        "source",
        &path,
        DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    seal.seal(&target, "target", &cancel).unwrap();
    drop(target);
    let marker = path.join("source-catalog.ref.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&marker).unwrap()).unwrap();
    value["generation"] = "../foreign".into();
    std::fs::write(marker, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(SourceStore::open(&path, DatabaseConfig::default()).is_err());
}
