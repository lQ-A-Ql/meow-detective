use domain::{GraphNode, NodeType};
use persistence_sqlite::{repositories::GraphStorageOps, DbResult};

use super::{GraphNodePageCursor, GraphRepo};

impl<M: crate::session::SourceAccessMode> GraphRepo<'_, M> {
    /// Retrieve a single graph node by id.
    pub fn get_node(&self, node_id: &str) -> DbResult<Option<GraphNode>> {
        self.conn.graph_get_node(node_id)
    }

    /// List graph nodes for a case, newest first.
    pub fn list_nodes_for_case(
        &self,
        case_id: &str,
        limit: u32,
        offset: u32,
    ) -> DbResult<Vec<GraphNode>> {
        self.conn.graph_list_nodes_for_case(case_id, limit, offset)
    }

    /// Continue listing graph nodes after a stable `(created_at, id)` key.
    pub fn list_nodes_for_case_after(
        &self,
        case_id: &str,
        limit: u32,
        after: Option<&GraphNodePageCursor>,
    ) -> DbResult<Vec<GraphNode>> {
        self.conn
            .graph_list_nodes_for_case_after(case_id, limit, after)
    }

    pub fn list_nodes_by_type_for_case_bounded(
        &self,
        case_id: &str,
        node_type: &NodeType,
        limit: u32,
    ) -> DbResult<Vec<GraphNode>> {
        self.conn
            .graph_list_nodes_by_type_for_case_bounded(case_id, node_type, limit)
    }
}
