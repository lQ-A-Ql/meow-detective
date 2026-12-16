//! Semantic case-session checks used by desktop boundary tests.

use crate::{CaseReadAccess, CaseReadSession, CaseWriteSession, DbResult};

#[derive(Debug, PartialEq, Eq)]
pub struct WriterPolicy {
    pub foreign_keys: i64,
    pub synchronous: i64,
    pub busy_timeout_ms: i64,
}

pub fn writer_policy(session: &CaseWriteSession) -> DbResult<WriterPolicy> {
    let conn = crate::session::read_conn(session);
    Ok(WriterPolicy {
        foreign_keys: conn.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?,
        synchronous: conn.query_row("PRAGMA synchronous", [], |row| row.get(0))?,
        busy_timeout_ms: conn.query_row("PRAGMA busy_timeout", [], |row| row.get(0))?,
    })
}

pub fn reader_query_only(session: &CaseReadSession) -> DbResult<bool> {
    Ok(crate::session::read_conn(session).query_row("PRAGMA query_only", [], |row| row.get(0))?)
}

pub fn read_only_case_rename_is_rejected(
    session: &CaseReadSession,
    case_id: &str,
) -> DbResult<bool> {
    let result = crate::session::read_conn(session).execute(
        "UPDATE cases SET name = 'unexpected reader write' WHERE id = ?1",
        [case_id],
    );
    match result {
        Err(rusqlite::Error::SqliteFailure(error, _))
            if error.code == rusqlite::ErrorCode::ReadOnly =>
        {
            Ok(true)
        }
        Err(error) => Err(error.into()),
        Ok(_) => Ok(false),
    }
}

/// Match the actual SQLite interruption without broadening the error taxonomy.
pub fn is_interrupt(error: &crate::DbError) -> bool {
    matches!(error, crate::DbError::Sqlite(rusqlite::Error::SqliteFailure(error, _))
        if error.code == rusqlite::ErrorCode::OperationInterrupted)
}

pub fn run_interruptible_calculation(
    session: &mut CaseWriteSession,
    on_started: impl FnOnce() + Send + 'static,
) -> DbResult<i64> {
    let connection = session.test_connection_mut();
    let mut on_started = Some(on_started);
    connection.progress_handler(
        1000,
        Some(move || {
            if let Some(callback) = on_started.take() {
                callback();
            }
            false
        }),
    )?;
    let result = connection.query_row(
        "WITH RECURSIVE n(x) AS (
            VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<100000000
         ) SELECT sum(x) FROM n",
        [],
        |row| row.get(0),
    );
    connection.progress_handler(0, None::<fn() -> bool>)?;
    result.map_err(Into::into)
}

pub fn file_catalog_object_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE name='file_entries' AND type IN ('table', 'view')",
        [],
        |row| row.get(0),
    )?)
}

pub fn application_file_entry_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    let conn = crate::session::read_conn(session);
    let has_table: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='file_entries')",
        [],
        |row| row.get(0),
    )?;
    if !has_table {
        return Ok(0);
    }
    Ok(conn.query_row("SELECT COUNT(*) FROM file_entries", [], |row| row.get(0))?)
}

/// Read every import set in the case, including registrations with no bound members.
pub fn linux_import_sets(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &domain::CaseId,
) -> DbResult<Vec<crate::repositories::linux_import_set_repo::LinuxImportSetRecord>> {
    use crate::repositories::linux_import_set_repo::LinuxImportSetRecord;
    let mut statement = crate::session::read_conn(session).prepare(
        "SELECT id,case_id,name,root_path,import_state,member_count,
                ready_count,failed_count,last_error
         FROM linux_import_sets WHERE case_id=?1 ORDER BY id",
    )?;
    let rows = statement.query_map([&case_id.0], |row| {
        Ok(LinuxImportSetRecord {
            id: row.get(0)?,
            case_id: row.get(1)?,
            name: row.get(2)?,
            root_path: row.get(3)?,
            import_state: row.get(4)?,
            member_count: row.get(5)?,
            ready_count: row.get(6)?,
            failed_count: row.get(7)?,
            last_error: row.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Select the first retained Ceph scope, including scopes without any member rows.
pub fn first_ceph_scope_id(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<Option<String>> {
    use rusqlite::OptionalExtension;
    Ok(crate::session::read_conn(session)
        .query_row(
            "SELECT id FROM linux_topology_scopes WHERE scope_kind='ceph' ORDER BY id LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?)
}
