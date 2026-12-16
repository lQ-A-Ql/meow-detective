use domain::graph_query::GraphSnapshot;
use persistence_source::repositories::GraphRepo;
use persistence_source::SourceReadAccess;

use super::GraphServiceError;

pub fn get_graph_snapshot(
    conn: &(impl SourceReadAccess + ?Sized),
    case_id: &str,
) -> Result<GraphSnapshot, GraphServiceError> {
    let snapshot = GraphRepo::new(conn)
        .get_snapshot(case_id)
        .map_err(|error| GraphServiceError::Other(format!("graph snapshot query: {error}")))?;
    let density = graph_density(snapshot.total_nodes, snapshot.total_edges);
    Ok(GraphSnapshot {
        node_count_by_type: snapshot.node_count_by_type,
        edge_count_by_type: snapshot.edge_count_by_type,
        total_nodes: snapshot.total_nodes,
        total_edges: snapshot.total_edges,
        density,
        largest_component_size: 0,
        data_source_count: 0,
        cross_source_entity_count: 0,
        cross_source_edge_count: 0,
        seed_ids: Vec::new(),
        projection_built_at: None,
        projection_status: "source".to_string(),
    })
}

pub(super) fn graph_density(total_nodes: u64, total_edges: u64) -> f64 {
    if total_nodes <= 1 {
        return 0.0;
    }
    (2 * total_edges) as f64 / (total_nodes * (total_nodes - 1)) as f64
}
