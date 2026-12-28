use super::version::MigrationHistory;
use rusqlite::Connection;

use crate::connection::DbResult;

pub(crate) fn run_all(conn: &Connection) -> DbResult<u32> {
    super::runner::run_migrations(conn, super::runner::MIGRATIONS)
}

pub(crate) fn run_new_case(conn: &Connection) -> DbResult<u32> {
    let migrations = super::runner::MIGRATIONS
        .iter()
        .map(|&(name, sql)| (name, new_case_sql(name, sql)))
        .collect::<Vec<_>>();
    super::runner::run_migrations(conn, &migrations)
}

fn new_case_sql<'a>(name: &str, sql: &'a str) -> &'a str {
    // Record the same milestones without creating retired notebook tables,
    // their cursor state, or sealed batches in a new case.
    match name {
        "0024_notebook" => include_str!("scripts/fragments/0024_investigation_steps.sql"),
        "0056_provenance_assertions" => {
            include_str!("scripts/fragments/0056_analysis_object_links.sql")
        }
        "0095_notebook_protocol" => {
            include_str!("scripts/fragments/0095_investigation_step_paging.sql")
        }
        "0026_correlation_cache"
        | "0049_forensic_ledger_batches"
        | "0102_retire_notebook_query_state"
        | "0108_retire_provenance_assertions" => "",
        _ => sql,
    }
}

pub(crate) fn current_version(conn: &Connection) -> DbResult<Option<String>> {
    conn.migration_version(super::runner::MIGRATIONS)
}

pub fn latest_version() -> &'static str {
    super::runner::MIGRATIONS
        .last()
        .map(|(name, _)| *name)
        .expect("migration registry must not be empty")
}
