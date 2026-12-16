//! Inspection helpers for staged catalog merge contracts.

use super::super::{session::read_conn, StagingReadAccess};
use crate::SourceReadAccess;
use persistence_sqlite::DbResult;

/// List the workspace indexes without exposing a query interface.
pub fn index_names(staging: &impl StagingReadAccess) -> DbResult<Vec<String>> {
    let mut statement = read_conn(staging)
        .prepare("SELECT name FROM sqlite_master WHERE type='index' ORDER BY name")?;
    let names = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(names)
}

/// Count SQLite detail tables which must stay absent from native source storage.
pub fn source_detail_table_count(source: &impl SourceReadAccess) -> DbResult<u64> {
    Ok(crate::session::read_conn(source).query_row(
        "SELECT COUNT(*) FROM sqlite_schema
         WHERE type = 'table'
           AND name IN ('file_entries', 'artifacts', 'timeline_events')",
        [],
        |row| row.get(0),
    )?)
}

/// Inspect source attachments after a failed merge.
pub fn source_attached_database_names(source: &impl SourceReadAccess) -> DbResult<Vec<String>> {
    let mut statement = crate::session::read_conn(source).prepare("PRAGMA database_list")?;
    let names = statement
        .query_map([], |row| row.get(1))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(names)
}
