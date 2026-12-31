use crate::connection::DbResult;
use domain::GraphEdge;

use super::{GraphRepo, GraphStorageOps};

impl<M: crate::CaseAccessMode> GraphRepo<'_, M> {
    /// Find a graph edge by its id.
    pub fn find_edge_by_id(&self, edge_id: &str) -> DbResult<Option<GraphEdge>> {
        self.conn.graph_find_edge_by_id(edge_id)
    }
}
