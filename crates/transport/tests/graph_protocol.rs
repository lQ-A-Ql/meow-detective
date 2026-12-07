use std::collections::HashMap;

use domain::graph_query::GraphSnapshot;
use prost::Message;
use transport::{graph, proto::meow::graph::v1 as wire};

#[test]
fn snapshot_response_preserves_uint64_counters_and_map_values() {
    let above_safe_integer = 9_007_199_254_740_993;
    let snapshot = GraphSnapshot {
        node_count_by_type: HashMap::from([("file".into(), u64::MAX)]),
        edge_count_by_type: HashMap::from([("references".into(), above_safe_integer)]),
        total_nodes: u64::MAX,
        total_edges: above_safe_integer,
        density: 0.5,
        largest_component_size: u64::MAX - 1,
        data_source_count: 2,
        cross_source_entity_count: above_safe_integer + 2,
        cross_source_edge_count: u64::MAX - 2,
        seed_ids: vec!["ds:source:node".into()],
        projection_built_at: None,
        projection_status: "ready".into(),
    };
    let response =
        wire::GetGraphSnapshotResponse::decode(graph::snapshot_response(Ok(snapshot)).as_slice())
            .unwrap();
    let Some(wire::get_graph_snapshot_response::Result::Value(snapshot)) = response.result else {
        panic!("graph snapshot is required");
    };
    assert_eq!(snapshot.node_count_by_type["file"], u64::MAX);
    assert_eq!(
        snapshot.edge_count_by_type["references"],
        above_safe_integer
    );
    assert_eq!(snapshot.total_nodes, u64::MAX);
    assert_eq!(snapshot.total_edges, above_safe_integer);
    assert_eq!(snapshot.largest_component_size, u64::MAX - 1);
    assert_eq!(snapshot.cross_source_entity_count, above_safe_integer + 2);
    assert_eq!(snapshot.cross_source_edge_count, u64::MAX - 2);
    assert!(snapshot.projection_built_at.is_none());
}
