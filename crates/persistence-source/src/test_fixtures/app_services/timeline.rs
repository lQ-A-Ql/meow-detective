//! Source-control journal fixtures for read-only timeline contract tests.

use crate::session::{read_conn, write_conn};
use crate::{SourceReadAccess, SourceWriteAccess};
use persistence_sqlite::DbResult;

pub fn use_delete_journal(access: &(impl SourceWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(access).pragma_update(None, "journal_mode", "DELETE")?;
    Ok(())
}

pub fn journal_mode(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<String> {
    Ok(read_conn(access).pragma_query_value(None, "journal_mode", |row| row.get(0))?)
}
