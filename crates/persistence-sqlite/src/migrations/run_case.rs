use rusqlite::Connection;

use crate::connection::DbResult;

pub(crate) fn run_all(conn: &Connection) -> DbResult<u32> {
    super::runner::run_migrations(conn, super::runner::MIGRATIONS)
}

pub(crate) fn remove_retired_tables_from_new_case(conn: &Connection) -> DbResult<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(
        "DROP TABLE evidence_citations;
         DROP TABLE notebook_entries;
         DROP TABLE forensic_ledger_batches;",
    )?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn current_version(conn: &Connection) -> DbResult<Option<String>> {
    super::version::current_version(conn, super::runner::MIGRATIONS, &[])
}

pub fn latest_version() -> &'static str {
    super::runner::MIGRATIONS
        .last()
        .map(|(name, _)| *name)
        .expect("migration registry must not be empty")
}
