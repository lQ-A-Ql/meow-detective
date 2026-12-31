use crate::connection::DbResult;

use super::{GraphRepo, GraphSnapshot, GraphStorageOps};

impl<M: crate::CaseAccessMode> GraphRepo<'_, M> {
    /// Compute aggregate graph statistics for a case.
    pub fn get_snapshot(&self, case_id: &str) -> DbResult<GraphSnapshot> {
        self.conn.graph_get_snapshot(case_id)
    }
}
