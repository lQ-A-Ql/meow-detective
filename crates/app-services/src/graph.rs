//! Named application capabilities for graph.

#[cfg(feature = "test-fixtures")]
pub use crate::graph_service::get_graph_node_for_case_read_only;
pub use crate::graph_service::{
    get_graph_snapshot_for_case_read_only, get_node_neighborhood_for_case_read_only,
    get_provenance_chain_for_case_read_only, list_graph_nodes, list_graph_nodes_for_case,
    query_graph_for_case_read_only, GraphServiceError,
};

pub use crate::infrastructure_graph_service::{
    get_infrastructure_graph, InfrastructureProjectionError,
};

pub fn list_storage_objects(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case: &domain::CaseId,
    before: Option<u64>,
    history: bool,
) -> persistence_sqlite::DbResult<domain::structure::StorageObjectPage> {
    persistence_sqlite::repositories::StorageObjectRepo::new(connection)
        .list_storage_objects(&case.0, before, history)
}
