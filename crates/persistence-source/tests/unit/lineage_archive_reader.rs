use super::cache::{ARCHIVE_CACHE_SCOPES, PROOF_CACHE_MAX_LEVEL_WIDTH, PROOF_NODE_CACHE_LIMIT};
use super::*;

#[test]
fn repeated_upper_nodes_are_loaded_once_per_archive_scope() {
    let mut nodes = ProofNodes::default();
    let mut reads = 0;
    for _ in 0..10_000 {
        for (archive, value) in [("first", 7), ("second", 8)] {
            let scope = nodes.scope(archive);
            let hash = nodes
                .get((scope, 9, 27), 256, || {
                    reads += 1;
                    Ok([value; 32])
                })
                .unwrap();
            assert_eq!(hash, [value; 32]);
        }
    }
    assert_eq!(reads, 2);
    for n in 2..=ARCHIVE_CACHE_SCOPES {
        nodes.scope(&format!("archive-{n}"));
    }
    assert_eq!(nodes.scopes.len(), 1);
    assert!(nodes.nodes.is_empty());
}

#[test]
fn proof_node_cache_bypasses_wide_levels_and_respects_capacity() {
    let mut nodes = ProofNodes::default();
    let scope = nodes.scope("one");
    for val in [1, 2] {
        assert_eq!(
            nodes
                .get((scope, 0, 1), PROOF_CACHE_MAX_LEVEL_WIDTH + 1, || Ok(
                    [val; 32]
                ))
                .unwrap(),
            [val; 32]
        );
    }
    assert!(nodes.nodes.is_empty());
    for position in 0..PROOF_NODE_CACHE_LIMIT as u64 {
        nodes
            .get((scope, 10, position), 4096, || Ok([0; 32]))
            .unwrap();
    }
    let another = nodes.scope("another");
    assert_eq!(
        nodes.get((another, 10, 0), 4096, || Ok([7; 32])).unwrap(),
        [7; 32]
    );
    assert_eq!(
        nodes
            .get((another, 10, 0), 4096, || panic!("cached"))
            .unwrap(),
        [7; 32]
    );
    assert_eq!(nodes.nodes.len(), PROOF_NODE_CACHE_LIMIT);
    assert!(!nodes.nodes.contains_key(&(scope, 10, 0)));
}

#[test]
fn record_scan_verifies_the_complete_sequence() {
    use persistence_fjall::{DatabaseConfig, PersistMode, WriteAction};

    let directory = tempfile::tempdir().unwrap();
    let store = SourceStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    let seal = ArchiveSeal {
        manifest: "manifest".into(),
        storage_key: "scope".into(),
        root: "unused".into(),
        index_digest: "unused".into(),
        receipt_id: "receipt".into(),
        count: 4,
        source_id: "source".into(),
        revision: 1,
        kind: "native-processing".into(),
        prior_sequence: 0,
    };
    // Ordinal zero shares the record prefix but stores the seal.
    let rows = (0..=seal.count)
        .map(|ordinal| WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key: record_key(&seal.storage_key, ordinal).unwrap(),
            value: ordinal.to_be_bytes().to_vec(),
        })
        .collect::<Vec<_>>();
    store
        .database()
        .write_batch(&rows, PersistMode::SyncAll)
        .unwrap();
    let snapshot = store.database().read_snapshot();
    let mut seen = Vec::new();
    super::super::scan::walk_records(&snapshot, &seal, |ordinal, bytes| {
        assert_eq!(bytes, ordinal.to_be_bytes());
        seen.push(ordinal);
        Ok(())
    })
    .unwrap();
    assert_eq!(seen, [1, 2, 3, 4]);
}

#[test]
fn reference_locator_rejects_unverified_indexes() {
    use persistence_fjall::{DatabaseConfig, PersistMode, WriteAction};
    use std::sync::atomic::AtomicBool;

    let dir = tempfile::tempdir().unwrap();
    let store = SourceStore::open(&dir.path().join("fixture"), DatabaseConfig::default()).unwrap();
    let mut seal = ArchiveSeal {
        manifest: "manifest".into(),
        storage_key: "scope".into(),
        root: "unused".into(),
        index_digest: "untrusted".into(),
        receipt_id: "receipt".into(),
        count: 1,
        source_id: "source".into(),
        revision: 1,
        kind: "namespace".into(),
        prior_sequence: 0,
    };
    let key = index_key(&seal.storage_key, Index::Reference, "test-ref", Some(1)).unwrap();
    let seal_key = record_key(&seal.storage_key, 0).unwrap();
    store
        .database()
        .write_batch(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key,
                value: 1u64.to_be_bytes().to_vec(),
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    let digest =
        super::super::scan::index_digest(&store.database().read_snapshot(), &seal.storage_key)
            .unwrap();
    let cancel = AtomicBool::new(false);
    assert_ne!(digest, seal.index_digest);
    store
        .database()
        .write_batch(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: seal_key.clone(),
                value: serde_json::to_vec(&seal).unwrap(),
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    let registration = |seal| Registration {
        intent: "intent".into(),
        sequence: 1,
        seal,
    };
    assert!(matches!(
        reference_lookup::prepare(
            dir.path(),
            store.database().read_snapshot(),
            "case",
            &[registration(seal.clone())],
            &cancel,
            &mut |_| {},
        ),
        Err(Error::Conflict("archive indexes"))
    ));

    seal.index_digest = digest;
    store
        .database()
        .write_batch(
            &[WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: seal_key,
                value: serde_json::to_vec(&seal).unwrap(),
            }],
            PersistMode::SyncAll,
        )
        .unwrap();
    assert!(matches!(
        reference_lookup::prepare(
            dir.path(),
            store.database().read_snapshot(),
            "case",
            &[registration(seal)],
            &cancel,
            &mut |_| {},
        ),
        Err(Error::Conflict("archive content"))
    ));
    let mut empty = reference_lookup::prepare(
        dir.path(),
        store.database().read_snapshot(),
        "case",
        &[],
        &cancel,
        &mut |_| panic!("empty history"),
    )
    .unwrap();
    assert!(empty("absent-ref").unwrap().is_none());
}
