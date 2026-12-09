//! Source identity encoding and identifier guards for `source.db`.

use domain::{DataSourceId, FileEntryId};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::Connection;

const SOURCE_ID_KEY: &str = "data_source_id";

pub fn configure_source_identity(conn: &Connection, source_id: &str) -> DbResult<()> {
    if let Some(owner) = self::source_id(conn)? {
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

pub fn source_id(conn: &Connection) -> DbResult<Option<String>> {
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
    if source_id(conn)?.as_deref() != Some(requested) {
        return Err(DbError::System("source detail owner mismatch".into()));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalFileId {
    pub data_source_id: DataSourceId,
    pub local_id: FileEntryId,
}

impl GlobalFileId {
    pub fn new(data_source_id: DataSourceId, local_id: FileEntryId) -> Self {
        Self {
            data_source_id,
            local_id,
        }
    }

    pub fn encode(&self) -> FileEntryId {
        FileEntryId(encode_source_scoped_id(
            &self.data_source_id,
            &self.local_id.0,
        ))
    }

    pub fn parse(value: &FileEntryId) -> DbResult<Self> {
        let (data_source_id, local_id) = parse_source_scoped_id("File id", &value.0)?;
        Ok(Self::new(data_source_id, FileEntryId(local_id)))
    }
}

pub fn encode_source_scoped_id(data_source_id: &DataSourceId, local_id: &str) -> String {
    format!("ds:{}:{}", data_source_id.0, local_id)
}

pub fn parse_source_scoped_id(label: &str, value: &str) -> DbResult<(DataSourceId, String)> {
    let Some(rest) = value.strip_prefix("ds:") else {
        return Err(DbError::System(format!(
            "{label} '{}' is not a source-scoped id",
            value
        )));
    };
    let Some((data_source_id, local_id)) = rest.split_once(':') else {
        return Err(DbError::System(format!(
            "{label} '{}' is missing source or local id",
            value
        )));
    };
    if data_source_id.is_empty() || local_id.is_empty() {
        return Err(DbError::System(format!(
            "{label} '{}' contains an empty source or local id",
            value
        )));
    }
    if !is_safe_data_source_id(data_source_id) {
        return Err(DbError::System(format!(
            "{label} '{}' contains an invalid source id",
            value
        )));
    }
    Ok((
        DataSourceId(data_source_id.to_string()),
        local_id.to_string(),
    ))
}

pub(super) fn is_safe_data_source_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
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
