use super::*;

fn flush_value(db: &SourceDatabase, value: u8) {
    let space = KeyspaceName::CatalogIndexes;
    db.write_batch(
        &[WriteAction::Put {
            keyspace: space,
            key: b"same-key".to_vec(),
            value: vec![value; 8192],
        }],
        PersistMode::SyncAll,
    )
    .unwrap();
    db.inner.keyspaces[&space]
        .rotate_memtable_and_wait()
        .unwrap();
    assert_value(db, value);
}

fn assert_value(db: &SourceDatabase, value: u8) {
    assert_eq!(
        db.read_snapshot()
            .get(KeyspaceName::CatalogIndexes, b"same-key")
            .unwrap(),
        Some(vec![value; 8192])
    );
}

#[test]
fn shared_cache_keeps_identical_keys_isolated_across_databases_and_reopen() {
    let tmp = tempfile::tempdir().unwrap();
    let open =
        |name| SourceDatabase::open(tmp.path().join(name), DatabaseConfig::default()).unwrap();
    let a = open("a");
    let b = open("b");
    flush_value(&a, 1);
    flush_value(&b, 2);
    let a_cache = a.memory_metrics();
    let b_cache = b.memory_metrics();
    assert!(a_cache.block_cache_bytes > 0);
    assert_eq!(a_cache.block_cache_bytes, b_cache.block_cache_bytes);
    assert_eq!(
        a_cache.block_cache_capacity_bytes,
        DatabaseConfig::default().cache_size_bytes
    );
    assert_eq!(
        a_cache.block_cache_capacity_bytes,
        b_cache.block_cache_capacity_bytes
    );
    assert_value(&a, 1);
    assert_value(&b, 2);
    drop(a);
    std::fs::rename(tmp.path().join("a"), tmp.path().join("closed-a")).unwrap();
    let a = open("a");
    flush_value(&a, 3);
    assert_value(&a, 3);
    assert_value(&b, 2);
    assert_value(&open("closed-a"), 1);
}

#[test]
fn default_block_cache_is_bounded_by_host_memory_and_custom_capacity_is_preserved() {
    use super::super::default_block_cache_bytes;
    const MIB: u64 = 1024 * 1024;
    assert_eq!(default_block_cache_bytes(None), 32 * MIB);
    assert_eq!(
        default_block_cache_bytes(Some(30 * 1024 * MIB - 1)),
        32 * MIB
    );
    assert_eq!(default_block_cache_bytes(Some(30 * 1024 * MIB)), 256 * MIB);
    assert_eq!(default_block_cache_bytes(Some(128 * 1024 * MIB)), 256 * MIB);
    let tmp = tempfile::tempdir().unwrap();
    let config = DatabaseConfig {
        cache_size_bytes: 8 * MIB,
        ..DatabaseConfig::default()
    };
    let private = SourceDatabase::open(tmp.path().join("private"), config).unwrap();
    let shared =
        SourceDatabase::open(tmp.path().join("shared"), DatabaseConfig::default()).unwrap();
    flush_value(&shared, 42);
    assert_eq!(private.memory_metrics().block_cache_capacity_bytes, 8 * MIB);
    assert_eq!(private.memory_metrics().block_cache_bytes, 0);
    assert!(shared.memory_metrics().block_cache_bytes > 0);
}

#[test]
fn streamed_batch_digest_preserves_existing_put_delete_wire_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let db = SourceDatabase::open(tmp.path(), DatabaseConfig::default()).unwrap();
    let space = KeyspaceName::CatalogIndexes;
    let (_, receipt) = db
        .write_streamed(PersistMode::SyncAll, |_, stream| {
            stream.put(space, b"key".to_vec(), b"value".to_vec())?;
            stream.delete(space, b"key".to_vec())?;
            Ok::<_, FjallStorageError>(())
        })
        .unwrap();
    let mut bytes = vec![0, space as u8];
    bytes.extend(3_u64.to_be_bytes());
    bytes.extend(b"key");
    bytes.extend(5_u64.to_be_bytes());
    bytes.extend(b"value");
    bytes.extend([1, space as u8]);
    bytes.extend(3_u64.to_be_bytes());
    bytes.extend(b"key");
    let expected: [u8; 32] = Sha256::digest(bytes).into();
    assert_eq!(receipt.operation_count, 2);
    assert_eq!(receipt.batch_digest, expected);
}

#[test]
fn lineage_and_source_databases_use_separate_process_cache_pools() {
    use super::super::shared_block_cache;
    let source = DatabaseConfig::default();
    let archive = source.clone().for_lineage_archive();
    let source_cache = shared_block_cache(&source).unwrap();
    let archive_cache = shared_block_cache(&archive).unwrap();
    assert!(!Arc::ptr_eq(&source_cache, &archive_cache));
    assert!(Arc::ptr_eq(
        &archive_cache,
        &shared_block_cache(&archive).unwrap()
    ));
    assert!(matches!(archive.cache_size_bytes / (1024 * 1024), 16 | 64));

    let root = tempfile::tempdir().unwrap();
    let a = SourceDatabase::open(root.path().join("source"), source.clone()).unwrap();
    let b = SourceDatabase::open(root.path().join("archive"), archive.clone()).unwrap();
    flush_value(&a, 4);
    flush_value(&b, 9);
    assert_value(&a, 4);
    assert_value(&b, 9);
    assert_eq!(
        a.memory_metrics().block_cache_capacity_bytes,
        source.cache_size_bytes
    );
    assert_eq!(
        b.memory_metrics().block_cache_capacity_bytes,
        archive.cache_size_bytes
    );
    drop(b);
    let reopened = SourceDatabase::open(root.path().join("archive"), archive).unwrap();
    reopened
        .write_batch_independent(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: b"lineage/meta".to_vec(),
                value: vec![7u8; 4096],
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    reopened.inner.keyspaces[&KeyspaceName::Meta]
        .rotate_memtable_and_wait()
        .unwrap();
    drop(reopened);
    let verified = SourceDatabase::open(
        root.path().join("archive"),
        DatabaseConfig::default().for_lineage_archive(),
    )
    .unwrap();
    assert_eq!(
        verified
            .read_snapshot()
            .get(KeyspaceName::Meta, b"lineage/meta")
            .unwrap(),
        Some(vec![7u8; 4096]),
    );
}
