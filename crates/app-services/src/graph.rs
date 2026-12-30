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
    version: Option<&str>,
) -> persistence_sqlite::DbResult<domain::structure::StorageObjectPage> {
    persistence_sqlite::repositories::StorageObjectRepo::new(connection)
        .list_storage_objects(&case.0, before, history, version)
}

pub fn list_cluster_scopes(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case: &domain::CaseId,
    before: Option<u64>,
    history: bool,
) -> persistence_sqlite::DbResult<Vec<domain::investigation::ClusterSnapshot>> {
    persistence_sqlite::repositories::TopologyProjectionRepo::new(connection)
        .list_snapshots(&case.0, before, history)
}

pub fn record_topology_judgment(
    connection: &mut persistence_sqlite::CaseWriteSession,
    case: &domain::CaseId,
    judgment: &domain::investigation::TopologyJudgment,
) -> persistence_sqlite::DbResult<u64> {
    connection.with_immediate_tx(|transaction| {
        persistence_sqlite::repositories::TopologyProjectionRepo::new(transaction)
            .record_judgment(&case.0, judgment)
    })
}
