use domain::{GraphEdge, GraphNode};
use persistence_sqlite::{repositories::GraphStorageOps, DbResult};

use super::GraphRepo;

impl<M: crate::session::SourceAccessMode> GraphRepo<'_, M> {
    pub fn insert_edges_in_transaction(&self, edges: &[GraphEdge]) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        self.insert_edges_batch_unchecked(edges)
    }

    /// Caller owns the transaction, so artifacts and nodes publish together.
    pub fn insert_nodes_in_transaction(&self, nodes: &[GraphNode]) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        self.insert_nodes_batch_unchecked(nodes)
    }

    /// Insert multiple graph nodes in a single transaction, returning the count inserted.
    pub fn insert_nodes_batch(&self, nodes: &[GraphNode]) -> DbResult<u64>
    where
        M: crate::session::SourceWriteMode,
    {
        self.conn.graph_insert_nodes_batch(nodes)
    }

    pub(crate) fn insert_nodes_batch_unchecked(&self, nodes: &[GraphNode]) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        self.conn.graph_insert_nodes_batch_unchecked(nodes)
    }

    /// Insert multiple graph edges in a single transaction, returning the count inserted.
    pub fn insert_edges_batch(&self, edges: &[GraphEdge]) -> DbResult<u64>
    where
        M: crate::session::SourceWriteMode,
    {
        self.conn.graph_insert_edges_batch(edges)
    }

    pub(crate) fn insert_edges_batch_unchecked(&self, edges: &[GraphEdge]) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        self.conn.graph_insert_edges_batch_unchecked(edges)
    }

    /// Delete all graph nodes and edges for a given case.
    pub fn delete_case_graph(&self, case_id: &str) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        self.conn.graph_delete_case(case_id)
    }
}
