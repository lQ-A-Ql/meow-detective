use domain::GraphEdge;
use persistence_sqlite::DbResult;
use rusqlite::params;

use super::mapping::EDGE_COLUMNS;
use super::{mapping::row_to_edge, GraphRepo};

impl<M: crate::session::SourceAccessMode> GraphRepo<'_, M> {
    /// Find a graph edge by its id.
    pub fn find_edge_by_id(&self, edge_id: &str) -> DbResult<Option<GraphEdge>> {
        let sql = format!("SELECT {EDGE_COLUMNS} FROM graph_edges WHERE id = ?1");
        let mut statement = self.conn.prepare(&sql)?;
        match statement.query_row(params![edge_id], row_to_edge) {
            Ok(edge) => Ok(Some(edge)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}
