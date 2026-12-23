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
fn predecode_budget_reserves_a_prefix_and_does_not_restart_after_overflow() {
    let first_charge = 4096 * 4 + std::mem::size_of::<PreparedRow>() * 2;
    let mut budget = PrefixBudget {
        remaining: first_charge * 2,
    };
    assert!(budget.admit(4096));
    assert!(!budget.admit(4097));
    assert!(!budget.admit(2));
    assert!(!PrefixBudget { remaining: 0 }.admit(2));
}

#[test]
fn registration_stream_resumes_after_cached_prefix_without_rereading_it() {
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
    let rows = (1..=seal.count)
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
    super::super::scan::walk_records(&snapshot, &seal, 2, |ordinal, bytes| {
        assert_eq!(bytes, ordinal.to_be_bytes());
        seen.push(ordinal);
        Ok(())
    })
    .unwrap();
    assert_eq!(seen, [3, 4]);
}
