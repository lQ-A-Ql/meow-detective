//! Source identity encoding and identifier guards for `source.db`.

pub use domain::global_file_id::{encode_source_scoped_id, parse_source_scoped_id, GlobalFileId};
use domain::{is_safe_data_source_id, DataSourceId};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::Connection;

const SOURCE_ID_KEY: &str = "data_source_id";

pub(crate) fn configure_source_identity_raw(conn: &Connection, source_id: &str) -> DbResult<()> {
    if let Some(owner) = self::source_id_raw(conn)? {
        if owner != source_id {
            return Err(DbError::System("source identity cannot be replaced".into()));
        }
        return Ok(());
    }
    conn.execute(
        "INSERT INTO source_meta(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        rusqlite::params![SOURCE_ID_KEY, source_id],
    )?;
    Ok(())
}

pub(crate) fn source_id_raw(conn: &Connection) -> DbResult<Option<String>> {
    match conn.query_row(
        "SELECT value FROM source_meta WHERE key = ?1",
        [SOURCE_ID_KEY],
        |row| row.get(0),
    ) {
        Ok(value) => Ok(Some(value)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => {
            let missing_table = matches!(
                &error,
                rusqlite::Error::SqliteFailure(code, message)
                    if code.extended_code == rusqlite::ffi::SQLITE_ERROR
                        && message.as_deref().is_some_and(|value| value.contains("no such table"))
            );
            if missing_table {
                Ok(None)
            } else {
                Err(error.into())
            }
        }
    }
}

pub(crate) fn require_owner(conn: &Connection, requested: &str) -> DbResult<()> {
    if source_id_raw(conn)?.as_deref() != Some(requested) {
        return Err(DbError::System("source detail owner mismatch".into()));
    }
    Ok(())
}

pub(crate) fn validate_source_storage_id(data_source_id: &DataSourceId) -> DbResult<()> {
    if is_safe_data_source_id(&data_source_id.0) {
        Ok(())
    } else {
        Err(DbError::System(format!(
            "Data source '{}' cannot own a case-managed directory",
            data_source_id.0
        )))
    }
}

pub fn configure_source_identity(
    access: &(impl crate::session::SourceWriteAccess + ?Sized),
    source_id: &str,
) -> DbResult<()> {
    configure_source_identity_raw(crate::session::write_conn(access), source_id)
}

pub fn source_id(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
) -> DbResult<Option<String>> {
    source_id_raw(crate::session::read_conn(access))
}
