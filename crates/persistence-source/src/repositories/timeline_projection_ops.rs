//! Source-local graph preparation for a bounded timeline projection.
use crate::session::{read_conn, write_conn};
use crate::{SourceReadAccess, SourceWriteAccess};
use persistence_sqlite::DbResult;

/// Hold the projection's graph scratch cache policy for the write scope.
pub struct TimelineGraphCache<'a> {
    conn: &'a rusqlite::Connection,
    previous: i64,
}

impl TimelineGraphCache<'_> {
    pub fn restore(self) -> DbResult<()> {
        self.conn.pragma_update(None, "cache_size", self.previous)?;
        Ok(())
    }
}

/// Apply the bounded cache used while the native timeline is projected to SQL graph rows.
pub fn begin_graph_cache(
    source: &(impl SourceWriteAccess + ?Sized),
) -> DbResult<TimelineGraphCache<'_>> {
    let conn = write_conn(source);
    let previous = conn.pragma_query_value(None, "cache_size", |row| row.get(0))?;
    conn.pragma_update(None, "cache_size", -(32 * 1024_i64))?;
    Ok(TimelineGraphCache { conn, previous })
}

/// Resolve the source-local case identity for its timeline graph.
pub fn source_case_id(
    source: &(impl SourceReadAccess + ?Sized),
    source_id: &str,
) -> DbResult<String> {
    Ok(read_conn(source).query_row(
        "SELECT case_id FROM data_sources WHERE id = ?1",
        [source_id],
        |row| row.get(0),
    )?)
}

/// Replace the complete timeline-derived graph partition in the enclosing source transaction.
pub fn clear_timeline_graph(
    source: &(impl SourceWriteAccess + ?Sized),
    case_id: &str,
) -> DbResult<()> {
    let conn = write_conn(source);
    conn.execute(
        "DELETE FROM graph_edges WHERE source_id IN (SELECT id FROM graph_nodes WHERE case_id = ?1 AND node_type = 'timeline_event')",
        [case_id],
    )?;
    conn.execute(
        "DELETE FROM graph_nodes WHERE case_id = ?1 AND node_type = 'timeline_event'",
        [case_id],
    )?;
    Ok(())
}
