use crate::connection::DbResult;
use rusqlite::Connection;

const MIGRATIONS: &[(&str, &str)] = &[
    ("case_graph_001", include_str!("scripts/case_graph_001.sql")),
    (
        "case_graph_002_retire_source_rows",
        include_str!("scripts/case_graph_002_retire_source_rows.sql"),
    ),
];

pub(crate) fn run_all(conn: &Connection) -> DbResult<u32> {
    super::runner::run_migrations(conn, MIGRATIONS)
}
