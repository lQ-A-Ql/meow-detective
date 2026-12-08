use persistence_fjall::{
    clone_verified_generation_with_control, seal_source_generation_with_control, DatabaseConfig,
    KeyspaceName, PersistMode, SourceStore, WriteAction,
};

fn put(keyspace: KeyspaceName, key: &[u8], value: &[u8]) -> WriteAction {
    WriteAction::Put {
        keyspace,
        key: key.to_vec(),
        value: value.to_vec(),
    }
}

#[test]
fn controlled_clone_shares_catalog_and_keeps_results_independent() {
    let source_root = tempfile::tempdir().unwrap();
    let source =
        SourceStore::open(source_root.path().join("source"), DatabaseConfig::default()).unwrap();
    let mut actions = (0..600u64)
        .map(|index| {
            let key = format!("catalog/{index:04}");
            let value = format!("value-{index}");
            put(
                KeyspaceName::CatalogRecords,
                key.as_bytes(),
                value.as_bytes(),
            )
        })
        .collect::<Vec<_>>();
    actions.push(put(KeyspaceName::Meta, b"clone/marker", b"source"));
    let receipt = source
        .database()
        .write_batch(&actions, PersistMode::SyncAll)
        .unwrap();

    seal_source_generation_with_control(
        &source,
        "source",
        "original",
        &hex::encode(receipt.batch_digest),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();

    let clone_path = source_root.path().join("source.fjall.clone");
    std::fs::create_dir_all(&clone_path).unwrap();
    let (clone, _verified) = clone_verified_generation_with_control(
        &source,
        &source.database().read_snapshot(),
        "source",
        &clone_path,
        DatabaseConfig::default(),
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_ne!(source.database().path(), clone.database().path());
    let snapshot = clone.database().read_snapshot();
    for index in [0u64, 511, 512, 599] {
        assert_eq!(
            snapshot
                .get(
                    KeyspaceName::CatalogRecords,
                    format!("catalog/{index:04}").as_bytes(),
                )
                .unwrap(),
            Some(format!("value-{index}").into_bytes())
        );
    }
    assert_eq!(
        snapshot.get(KeyspaceName::Meta, b"clone/marker").unwrap(),
        Some(b"source".to_vec())
    );
    drop(snapshot);

    clone
        .write_raw(
            KeyspaceName::Meta,
            b"clone/marker".to_vec(),
            b"clone".to_vec(),
            PersistMode::SyncAll,
        )
        .unwrap();
    let source_snapshot = source.database().read_snapshot();
    assert_eq!(
        source_snapshot
            .get(KeyspaceName::Meta, b"clone/marker")
            .unwrap(),
        Some(b"source".to_vec())
    );
    assert_eq!(
        source_snapshot
            .get(KeyspaceName::CatalogRecords, b"catalog/0599")
            .unwrap(),
        Some(b"value-599".to_vec())
    );
    drop(source_snapshot);
    drop(clone);

    let reopened = SourceStore::open(&clone_path, DatabaseConfig::default()).unwrap();
    let snapshot = reopened.database().read_snapshot();
    assert_eq!(
        snapshot.get(KeyspaceName::Meta, b"clone/marker").unwrap(),
        Some(b"clone".to_vec())
    );
    assert_eq!(
        snapshot
            .get(KeyspaceName::CatalogRecords, b"catalog/0000")
            .unwrap(),
        Some(b"value-0".to_vec())
    );
}
