use persistence_sqlite::{repositories::GraphStorageOps, DbResult};

use super::{GraphRepo, GraphSnapshot};

impl<M: crate::session::SourceAccessMode> GraphRepo<'_, M> {
    pub fn file_tree_counts(&self) -> DbResult<(u64, u64)> {
        let nodes = self.conn.query_row(
            "SELECT COUNT(*) FROM graph_nodes WHERE node_type = 'file'",
            [],
            |row| row.get(0),
        )?;
        let edges = self.conn.query_row(
            "SELECT COUNT(*) FROM graph_edges WHERE edge_type = 'contains'",
            [],
            |row| row.get(0),
        )?;
        Ok((nodes, edges))
    }

    /// Compute aggregate graph statistics for a case.
    pub fn get_snapshot(&self, case_id: &str) -> DbResult<GraphSnapshot> {
        self.conn.graph_get_snapshot(case_id)
    }
}
