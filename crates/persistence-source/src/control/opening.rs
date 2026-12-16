//! Opening, schema verification, and WAL durability for `source.db`.

use super::identity::validate_source_storage_id;
use super::path_safety::{
    safe_case_managed_destination, safe_case_relative_path, safe_existing_case_path,
};
use super::paths::{canonical_source_db_rel_path, source_db_path};
use domain::DataSourceId;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::DataSourceStorage;
use persistence_sqlite::DbError;
use persistence_sqlite::DbResult;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// Current `source.db` migration schema version owned by `persistence-source`.
pub fn latest_source_schema_version() -> &'static str {
    crate::migrations::runner::latest_source_version()
}

/// Verify that a ready source's registered and physical `source.db` schema versions match current.
pub fn verify_registered_source_schema_current(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    data_source_id: &DataSourceId,
    storage: &DataSourceStorage,
) -> DbResult<()> {
    let expected = latest_source_schema_version();
    if storage.schema_version.as_deref() != Some(expected) {
        return Err(DbError::System(format!(
            "data source '{}' source DB schema is obsolete; re-import is required",
            data_source_id.0
        )));
    }
    let source_path = registered_source_db_path(case_conn, case_root, data_source_id)?;
    let source_conn = open_source_database_read_only_raw(&source_path)?;
    let actual = crate::migrations::runner::current_version(&source_conn)?;
    if actual.as_deref() != Some(expected) {
        return Err(DbError::System(format!(
            "data source '{}' physical source DB schema is obsolete; re-import is required",
            data_source_id.0
        )));
    }
    Ok(())
}

/// Open (or create) a source database at an explicit path and bind its source
/// identity plus Fjall detail-root metadata.
///
/// Tests and callers that do not go through the registered case-root layout use
/// this helper so they get exactly the same detail-store configuration as
/// [`open_source_db`].
pub(crate) fn open_source_database_raw(path: &Path, source_id: &str) -> DbResult<Connection> {
    let connection = super::connections::open_tracked(path, true, super::database::open_or_create)?;
    super::identity::configure_source_identity_raw(&connection, source_id)?;
    super::generation::configure_source_fjall_raw(&connection, path)?;
    Ok(connection)
}

pub(crate) fn open_existing_source_database_raw(path: &Path) -> DbResult<Connection> {
    super::connections::open_tracked(path, false, super::database::open_existing)
}

pub(crate) fn open_source_database_read_only_raw(path: &Path) -> DbResult<Connection> {
    super::connections::open_tracked(path, false, super::database::open_read_only)
}

pub(crate) fn open_source_db_raw(
    case_root: &Path,
    data_source_id: &DataSourceId,
) -> DbResult<Connection> {
    validate_source_storage_id(data_source_id)?;
    let started = std::time::Instant::now();
    std::fs::create_dir_all(case_root.join("artifacts").join("objects"))?;
    let database_path = source_db_path(case_root, data_source_id);
    let connection = open_source_database_raw(&database_path, &data_source_id.0)?;
    tracing::debug!(
        data_source_id = %data_source_id.0,
        elapsed_ms = started.elapsed().as_millis(),
        "Source control database opened"
    );
    Ok(connection)
}

pub(crate) fn open_registered_source_db_raw(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    data_source_id: &DataSourceId,
) -> DbResult<Connection> {
    let storage = DataSourceRepo::new(case_conn)
        .find_storage(data_source_id)?
        .ok_or_else(|| DbError::System(format!("Data source '{}' not found", data_source_id.0)))?;
    open_registered_source_db_with_storage_raw(case_root, data_source_id, &storage)
}

pub(crate) fn open_registered_source_db_with_storage_raw(
    case_root: &Path,
    data_source_id: &DataSourceId,
    storage: &DataSourceStorage,
) -> DbResult<Connection> {
    let db_path = registered_source_db_path_with_storage(case_root, data_source_id, storage)?;
    let expected_schema_version = crate::migrations::runner::latest_source_version();
    if storage.schema_version.as_deref() != Some(expected_schema_version) {
        return Err(DbError::System(format!(
            "Data source '{}' source DB schema is obsolete; re-import is required",
            data_source_id.0
        )));
    }
    let read_only = open_source_database_read_only_raw(&db_path)?;
    let actual_schema_version = crate::migrations::runner::current_version(&read_only)?;
    if actual_schema_version.as_deref() != Some(expected_schema_version) {
        return Err(DbError::System(format!(
            "Data source '{}' physical source DB schema is obsolete; re-import is required",
            data_source_id.0
        )));
    }
    drop(read_only);
    open_existing_source_database_raw(&db_path)
}

pub(crate) fn open_registered_source_db_read_only_raw(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    data_source_id: &DataSourceId,
) -> DbResult<Connection> {
    let storage = DataSourceRepo::new(case_conn)
        .find_storage(data_source_id)?
        .ok_or_else(|| DbError::System(format!("Data source '{}' not found", data_source_id.0)))?;
    open_registered_source_db_read_only_with_storage_raw(case_root, data_source_id, &storage)
}

pub(crate) fn open_registered_source_db_read_only_with_storage_raw(
    case_root: &Path,
    data_source_id: &DataSourceId,
    storage: &DataSourceStorage,
) -> DbResult<Connection> {
    let expected = crate::migrations::runner::latest_source_version();
    let registered_schema_version = storage.schema_version.as_deref().ok_or_else(|| {
        DbError::System(format!(
            "Data source '{}' is missing source DB schema version",
            data_source_id.0
        ))
    })?;
    if registered_schema_version != expected {
        return Err(DbError::System(format!(
            "Data source '{}' uses an obsolete source DB schema; re-import is required",
            data_source_id.0
        )));
    }
    let db_path = registered_source_db_path_with_storage(case_root, data_source_id, storage)?;
    let connection = open_source_database_read_only_raw(&db_path)?;
    let actual_schema_version = crate::migrations::runner::current_version(&connection)?;
    let actual_schema_version = actual_schema_version.as_deref().ok_or_else(|| {
        DbError::System(format!(
            "Data source '{}' physical source DB has no schema version",
            data_source_id.0
        ))
    })?;
    if actual_schema_version != registered_schema_version {
        return Err(DbError::System(format!(
            "Data source '{}' source DB schema metadata is inconsistent; registered '{}', physical '{}'",
            data_source_id.0, registered_schema_version, actual_schema_version
        )));
    }
    if actual_schema_version != expected {
        return Err(DbError::System(format!(
            "Data source '{}' physical source DB schema is obsolete; re-import is required",
            data_source_id.0
        )));
    }
    Ok(connection)
}

pub fn registered_source_db_path(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    data_source_id: &DataSourceId,
) -> DbResult<PathBuf> {
    let storage = DataSourceRepo::new(case_conn)
        .find_storage(data_source_id)?
        .ok_or_else(|| DbError::System(format!("Data source '{}' not found", data_source_id.0)))?;
    registered_source_db_path_with_storage(case_root, data_source_id, &storage)
}

fn registered_source_db_path_with_storage(
    case_root: &Path,
    data_source_id: &DataSourceId,
    storage: &DataSourceStorage,
) -> DbResult<PathBuf> {
    if storage.storage_model != "source_db" {
        return Err(DbError::System(format!(
            "Data source '{}' uses unsupported storage model '{}'",
            data_source_id.0, storage.storage_model
        )));
    }
    if storage.schema_version.is_none() {
        return Err(DbError::System(format!(
            "Data source '{}' is missing source DB schema version; re-import is required",
            data_source_id.0
        )));
    }
    let rel_path = storage.source_db_rel_path.as_deref().ok_or_else(|| {
        DbError::System(format!(
            "Data source '{}' is missing source DB path; re-import is required",
            data_source_id.0
        ))
    })?;
    if rel_path.replace('\\', "/") != canonical_source_db_rel_path(data_source_id) {
        return Err(DbError::System(format!(
            "Data source '{}' is bound to a non-canonical source DB path; re-import is required",
            data_source_id.0
        )));
    }
    let db_path = safe_case_relative_path(case_root, rel_path)?;
    if !db_path.exists() {
        return Err(DbError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!(
                "Data source '{}' source DB is missing at {}; re-import is required",
                data_source_id.0,
                db_path.display()
            ),
        )));
    }
    safe_existing_case_path(case_root, &db_path)
}

pub fn registered_source_index_dir(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    data_source_id: &DataSourceId,
) -> DbResult<PathBuf> {
    let storage = DataSourceRepo::new(case_conn)
        .find_storage(data_source_id)?
        .ok_or_else(|| DbError::System(format!("Data source '{}' not found", data_source_id.0)))?;
    if storage.storage_model != "source_db" {
        return Err(DbError::System(format!(
            "Data source '{}' uses unsupported storage model '{}'",
            data_source_id.0, storage.storage_model
        )));
    }
    let rel_path = storage.index_rel_path.ok_or_else(|| {
        DbError::System(format!(
            "Data source '{}' is missing search index path; re-import is required",
            data_source_id.0
        ))
    })?;
    let index_dir = safe_case_relative_path(case_root, &rel_path)?;
    safe_case_managed_destination(case_root, &index_dir)
}

pub(crate) fn checkpoint_source_db_raw(conn: &Connection) -> DbResult<()> {
    let (busy, log_frames, checkpointed_frames): (u32, u64, u64) =
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    if busy != 0 || log_frames != checkpointed_frames {
        return Err(DbError::System(format!(
            "Source DB WAL checkpoint did not converge: busy={busy}, logFrames={log_frames}, checkpointedFrames={checkpointed_frames}"
        )));
    }
    Ok(())
}

pub(crate) fn verify_source_db_integrity_raw(conn: &Connection) -> DbResult<()> {
    let result = conn.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))?;
    if result.eq_ignore_ascii_case("ok") {
        return Ok(());
    }
    Err(DbError::System(format!(
        "Source DB integrity check failed: {result}"
    )))
}

pub fn open_source_database(path: &Path, source_id: &str) -> DbResult<crate::SourceWriteSession> {
    Ok(crate::SourceWriteSession::from_connection(
        open_source_database_raw(path, source_id)?,
    ))
}
pub fn open_existing_source_database(path: &Path) -> DbResult<crate::SourceWriteSession> {
    Ok(crate::SourceWriteSession::from_connection(
        open_existing_source_database_raw(path)?,
    ))
}
pub fn open_source_database_read_only(path: &Path) -> DbResult<crate::SourceReadSession> {
    Ok(crate::SourceReadSession::from_connection(
        open_source_database_read_only_raw(path)?,
    ))
}
pub fn open_source_db(root: &Path, id: &DataSourceId) -> DbResult<crate::SourceWriteSession> {
    Ok(crate::SourceWriteSession::from_connection(
        open_source_db_raw(root, id)?,
    ))
}
pub fn open_registered_source_db(
    case: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    id: &DataSourceId,
) -> DbResult<crate::SourceWriteSession> {
    Ok(crate::SourceWriteSession::from_connection(
        open_registered_source_db_raw(case, root, id)?,
    ))
}
pub fn open_registered_source_db_with_storage(
    root: &Path,
    id: &DataSourceId,
    storage: &DataSourceStorage,
) -> DbResult<crate::SourceWriteSession> {
    Ok(crate::SourceWriteSession::from_connection(
        open_registered_source_db_with_storage_raw(root, id, storage)?,
    ))
}
pub fn open_registered_source_db_read_only(
    case: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    id: &DataSourceId,
) -> DbResult<crate::SourceReadSession> {
    Ok(crate::SourceReadSession::from_connection(
        open_registered_source_db_read_only_raw(case, root, id)?,
    ))
}
pub fn open_registered_source_db_read_only_with_storage(
    root: &Path,
    id: &DataSourceId,
    storage: &DataSourceStorage,
) -> DbResult<crate::SourceReadSession> {
    Ok(crate::SourceReadSession::from_connection(
        open_registered_source_db_read_only_with_storage_raw(root, id, storage)?,
    ))
}
pub fn checkpoint_source_db(source: &(impl crate::SourceWriteAccess + ?Sized)) -> DbResult<()> {
    checkpoint_source_db_raw(crate::session::write_conn(source))
}
pub fn verify_source_db_integrity(
    source: &(impl crate::SourceReadAccess + ?Sized),
) -> DbResult<()> {
    verify_source_db_integrity_raw(crate::session::read_conn(source))
}
