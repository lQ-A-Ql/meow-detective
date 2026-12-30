use crate::connection::DbResult;
use rusqlite::Connection;

const MIGRATIONS: &[(&str, &str)] =
    &[("case_graph_001", include_str!("scripts/case_graph_001.sql"))];

pub(crate) fn run_all(conn: &Connection) -> DbResult<u32> {
    super::runner::run_migrations(conn, MIGRATIONS)
}
