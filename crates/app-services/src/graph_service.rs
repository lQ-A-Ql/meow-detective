mod case_graph;
mod error;
#[cfg(feature = "test-fixtures")]
mod node_lookup;
mod pagination;
mod query;
mod snapshot;
mod source_aggregation;

pub use error::GraphServiceError;
#[cfg(feature = "test-fixtures")]
pub use node_lookup::get_graph_node_for_case_read_only;
pub use pagination::{list_graph_nodes, list_graph_nodes_for_case};
pub(crate) use source_aggregation::rebuild_case_graph_for_case;
pub use source_aggregation::{
    get_graph_snapshot_for_case_read_only, get_node_neighborhood_for_case_read_only,
    get_provenance_chain_for_case_read_only, query_graph_for_case_read_only,
};

#[cfg(test)]
#[path = "../tests/unit/graph_service.rs"]
mod tests;
