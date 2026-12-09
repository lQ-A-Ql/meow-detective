use persistence_fjall::{DatabaseConfig, SourceStore};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::Connection;
use std::sync::Arc;

const FJALL_ROOT_KEY: &str = "fjall_root";
use crate::control::identity::source_id;

pub fn require_source_store(conn: &Connection) -> DbResult<Arc<SourceStore>> {
    if source_id(conn)?.is_none() {
        return Err(DbError::System("source identity is missing".into()));
    }
    open_store(conn)?.ok_or_else(|| DbError::System("source detail storage is missing".into()))
}

pub fn open_store(conn: &Connection) -> DbResult<Option<Arc<SourceStore>>> {
    open_store_with_policy(conn, false)
}

pub fn open_store_for_write(conn: &Connection) -> DbResult<Option<Arc<SourceStore>>> {
    let query_only: bool = conn.pragma_query_value(None, "query_only", |row| row.get(0))?;
    if query_only || conn.is_readonly("main")? {
        return Err(DbError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "source connection is read-only",
        )));
    }
    open_store_with_policy(conn, true)
}

fn open_store_with_policy(
    conn: &Connection,
    create_missing: bool,
) -> DbResult<Option<Arc<SourceStore>>> {
    if !create_missing {
        if let Some(pin) = super::pinned_generation(conn) {
            return Ok(Some(Arc::clone(&pin.store)));
        }
    }
    let root: Option<String> = match conn.query_row(
        "SELECT value FROM source_meta WHERE key = ?1",
        [FJALL_ROOT_KEY],
        |row| row.get(0),
    ) {
        Ok(value) => Some(value),
        Err(rusqlite::Error::QueryReturnedNoRows) => None,
        Err(error) => {
            let missing_table = matches!(
                &error,
                rusqlite::Error::SqliteFailure(code, message)
                    if code.extended_code == rusqlite::ffi::SQLITE_ERROR
                        && message.as_deref().is_some_and(|value| value.contains("no such table"))
            );
            if missing_table {
                None
            } else {
                return Err(error.into());
            }
        }
    };
    let Some(name) = root else {
        if source_id(conn)?.is_some() {
            return Err(DbError::System("source detail storage is missing".into()));
        }
        return Ok(None);
    };
    crate::control::generation::validate_generation_name(&name)?;
    let database_path: String = conn.query_row(
        "SELECT file FROM pragma_database_list WHERE name = 'main'",
        [],
        |row| row.get(0),
    )?;
    let parent = std::path::Path::new(&database_path)
        .parent()
        .ok_or_else(|| DbError::System("source database has no directory".into()))?;
    let path = parent.join(name);
    if !path.is_dir() {
        if !create_missing {
            return Err(DbError::System(
                "source generation directory is missing".into(),
            ));
        }
        std::fs::create_dir_all(&path)?;
    }
    super::registry::open_shared_source_store(&path, DatabaseConfig::default())
        .map(Some)
        .map_err(|error| DbError::System(error.to_string()))
}
