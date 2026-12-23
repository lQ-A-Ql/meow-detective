use super::*;

#[test]
fn repeated_upper_nodes_are_loaded_once_per_archive_scope() {
    let mut nodes = ProofNodes::default();
    nodes.select("first");
    let mut reads = 0;
    for _ in 0..10_000 {
        let hash = nodes
            .get(9, 27, 256, || {
                reads += 1;
                Ok([7; 32])
            })
            .unwrap();
        assert_eq!(hash, [7; 32]);
    }
    assert_eq!(reads, 1);
    nodes.select("second");
    assert_eq!(nodes.get(9, 27, 256, || Ok([8; 32])).unwrap(), [8; 32]);
    nodes.select("first");
    assert!(nodes
        .get(9, 27, 256, || Err(Error::Conflict("missing archive entry")))
        .is_err());
}

#[test]
fn proof_node_cache_bypasses_wide_levels_and_respects_capacity() {
    let mut nodes = ProofNodes::default();
    nodes.select("one");
    for val in [1, 2] {
        assert_eq!(
            nodes
                .get(0, 1, PROOF_CACHE_MAX_LEVEL_WIDTH + 1, || Ok([val; 32]))
                .unwrap(),
            [val; 32]
        );
    }
    assert!(nodes.nodes.is_empty());
    for position in 0..PROOF_NODE_CACHE_LIMIT as u64 {
        nodes.get(10, position, 4096, || Ok([0; 32])).unwrap();
    }
    for val in [1, 2] {
        assert_eq!(
            nodes
                .get(10, PROOF_NODE_CACHE_LIMIT as u64, 4096, || Ok([val; 32]))
                .unwrap(),
            [val; 32]
        );
    }
    assert_eq!(nodes.nodes.len(), PROOF_NODE_CACHE_LIMIT);
}
