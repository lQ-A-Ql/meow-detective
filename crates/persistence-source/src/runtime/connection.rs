use persistence_fjall::{DatabaseConfig, SourceStore};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::Connection;
use std::sync::Arc;

const FJALL_ROOT_KEY: &str = "fjall_root";
use crate::control::identity::source_id_raw;

pub(crate) fn require_source_store_raw(conn: &Connection) -> DbResult<Arc<SourceStore>> {
    if source_id_raw(conn)?.is_none() {
        return Err(DbError::System("source identity is missing".into()));
    }
    open_store_raw(conn)?.ok_or_else(|| DbError::System("source detail storage is missing".into()))
}

pub(crate) fn open_store_raw(conn: &Connection) -> DbResult<Option<Arc<SourceStore>>> {
    open_store_with_policy(conn, false)
}

pub(crate) fn open_store_for_write_raw(conn: &Connection) -> DbResult<Option<Arc<SourceStore>>> {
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
        if source_id_raw(conn)?.is_some() {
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
    super::registry::open_store(&path, DatabaseConfig::default())
        .map(Some)
        .map_err(|error| DbError::System(error.to_string()))
}

/// Open the bound source generation without exposing write capabilities.
pub fn open_store(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
) -> DbResult<Option<persistence_fjall::SourceReadHandle>> {
    Ok(open_store_from_access_raw(access)?.map(|store| store.database().read_handle()))
}

/// Require a bound source generation without exposing write capabilities.
pub fn require_source_store(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
) -> DbResult<persistence_fjall::SourceReadHandle> {
    Ok(require_source_store_from_access_raw(access)?
        .database()
        .read_handle())
}

pub fn open_store_for_write(
    access: &(impl crate::session::SourceWriteAccess + ?Sized),
) -> DbResult<Option<Arc<SourceStore>>> {
    open_store_for_write_raw(crate::session::write_conn(access))
}

pub fn require_source_store_for_write(
    access: &(impl crate::session::SourceWriteAccess + ?Sized),
) -> DbResult<Arc<SourceStore>> {
    require_source_store_raw(crate::session::write_conn(access))
}

/// Open a captured source read scope while retaining its exact generation pin.
pub(crate) fn open_store_from_access_raw(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
) -> DbResult<Option<Arc<SourceStore>>> {
    if let Some(handle) = access.read_store_override() {
        return store_from_read_handle_raw(&handle).map(Some);
    }
    open_store_raw(crate::session::read_conn(access))
}

pub(crate) fn require_source_store_from_access_raw(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
) -> DbResult<Arc<SourceStore>> {
    if crate::control::identity::source_id_raw(crate::session::read_conn(access))?.is_none() {
        return Err(DbError::System("source identity is missing".into()));
    }
    open_store_from_access_raw(access)?
        .ok_or_else(|| DbError::System("source detail storage is missing".into()))
}

pub(crate) fn pin_source_store_at_path_raw(path: &std::path::Path) -> DbResult<Arc<SourceStore>> {
    super::registry::open_store(path, DatabaseConfig::default())
        .map_err(|error| DbError::System(error.to_string()))
}

fn store_from_read_handle_raw(
    handle: &persistence_fjall::SourceReadHandle,
) -> DbResult<Arc<SourceStore>> {
    pin_source_store_at_path_raw(handle.path())
}

/// Open the exact source generation selected by an opaque read capability.
pub fn open_source_for_read(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
) -> DbResult<super::ReadOnlySourceStorageHandle> {
    open_bound_source_read_only(access).map_err(|error| match error {
        super::StorageRuntimeError::Control(error) => error,
        other => DbError::System(other.to_string()),
    })
}

/// Retain the selected generation and distinguish control errors from storage errors.
pub fn open_bound_source_read_only(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
) -> Result<super::ReadOnlySourceStorageHandle, super::StorageRuntimeError> {
    let store = require_source_store_from_access_raw(access)
        .map_err(super::StorageRuntimeError::Control)?;
    Ok(super::ReadOnlyStorageRuntime::open(store.database().path())?.source())
}
