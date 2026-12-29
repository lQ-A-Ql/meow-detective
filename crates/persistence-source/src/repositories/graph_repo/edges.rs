use domain::GraphEdge;
use persistence_sqlite::{repositories::GraphStorageOps, DbResult};

use super::GraphRepo;

impl<M: crate::session::SourceAccessMode> GraphRepo<'_, M> {
    /// Find a graph edge by its id.
    pub fn find_edge_by_id(&self, edge_id: &str) -> DbResult<Option<GraphEdge>> {
        self.conn.graph_find_edge_by_id(edge_id)
    }
}
