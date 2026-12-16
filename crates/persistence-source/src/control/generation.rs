//! Resolve the active native generation from the source control database.

use super::identity::validate_source_storage_id;
use super::paths::source_db_path;
use domain::DataSourceId;
use persistence_sqlite::{DbError, DbResult};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

const FJALL_ROOT_KEY: &str = "fjall_root";

pub(crate) fn configure_source_fjall_raw(conn: &Connection, source_db: &Path) -> DbResult<()> {
    let file_name = source_db
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let root_name = file_name
        .strip_prefix("source.db.build.")
        .map(|attempt| format!("source.fjall.build.{attempt}"))
        .unwrap_or_else(|| "source.fjall".to_owned());
    conn.execute(
        "INSERT INTO source_meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO NOTHING",
        rusqlite::params![FJALL_ROOT_KEY, root_name],
    )?;
    Ok(())
}

pub(crate) fn bind_generation_raw(conn: &Connection, name: &str) -> DbResult<()> {
    validate_generation_name(name)?;
    let changed = conn.execute(
        "UPDATE source_meta SET value = ?1 WHERE key = ?2",
        rusqlite::params![name, FJALL_ROOT_KEY],
    )?;
    if changed != 1 {
        return Err(DbError::System(
            "source generation binding is missing".into(),
        ));
    }
    Ok(())
}

pub(crate) fn bind_generation_if_current_raw(
    conn: &Connection,
    expected: &str,
    name: &str,
) -> DbResult<()> {
    validate_generation_name(expected)?;
    validate_generation_name(name)?;
    let changed = conn.execute(
        "UPDATE source_meta SET value = ?1 WHERE key = ?2 AND value = ?3",
        rusqlite::params![name, FJALL_ROOT_KEY, expected],
    )?;
    if changed != 1 {
        return Err(DbError::System(
            "source generation changed before publication".into(),
        ));
    }
    Ok(())
}

pub(crate) fn generation_name_raw(conn: &Connection) -> DbResult<String> {
    conn.query_row(
        "SELECT value FROM source_meta WHERE key = ?1",
        [FJALL_ROOT_KEY],
        |row| row.get(0),
    )
    .map_err(Into::into)
}

pub fn current_source_generation_root(
    case_root: &Path,
    source_id: &DataSourceId,
) -> DbResult<PathBuf> {
    let (_, generation) = open_current_source_generation(case_root, source_id)?;
    Ok(generation)
}

pub(crate) fn open_current_source_generation(
    case_root: &Path,
    source_id: &DataSourceId,
) -> DbResult<(Connection, PathBuf)> {
    validate_source_storage_id(source_id)?;
    let connection =
        super::opening::open_source_database_read_only_raw(&source_db_path(case_root, source_id))?;
    let generation = bound_source_generation_root_raw(&connection, source_id)?;
    let case = std::fs::canonicalize(case_root)?;
    let source = std::fs::canonicalize(
        source_db_path(case_root, source_id)
            .parent()
            .ok_or_else(|| DbError::System("source database has no parent".into()))?,
    )?;
    let actual = std::fs::canonicalize(&generation)?;
    if !source.starts_with(&case) || actual.parent() != Some(source.as_path()) {
        return Err(DbError::System(
            "source generation is outside its source directory".into(),
        ));
    }
    persistence_fjall::read_source_generation_manifest_at_path(&actual, &source_id.0)
        .map_err(|error| DbError::System(error.to_string()))?;
    Ok((connection, generation))
}

pub(crate) fn bound_source_generation_root_raw(
    connection: &Connection,
    expected_source: &DataSourceId,
) -> DbResult<PathBuf> {
    validate_source_storage_id(expected_source)?;
    super::identity::require_owner(connection, &expected_source.0)?;
    let name: String = connection.query_row(
        "SELECT value FROM source_meta WHERE key = 'fjall_root'",
        [],
        |row| row.get(0),
    )?;
    validate_generation_name(&name)?;
    let database_path: String = connection.query_row(
        "SELECT file FROM pragma_database_list WHERE name = 'main'",
        [],
        |row| row.get(0),
    )?;
    let parent = Path::new(&database_path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| DbError::System("source control database has no directory".into()))?;
    Ok(parent.join(name))
}

pub(crate) fn validate_generation_name(name: &str) -> DbResult<()> {
    if (name != "source.fjall" && !name.starts_with("source.fjall.build."))
        || name.contains(['/', '\\', ':', '\0'])
        || name.ends_with('.')
    {
        return Err(DbError::System("invalid source generation name".into()));
    }
    Ok(())
}

pub fn configure_source_fjall(
    access: &(impl crate::session::SourceWriteAccess + ?Sized),
    source_db: &Path,
) -> DbResult<()> {
    configure_source_fjall_raw(crate::session::write_conn(access), source_db)
}

pub fn bind_generation(
    access: &(impl crate::session::SourceWriteAccess + ?Sized),
    name: &str,
) -> DbResult<()> {
    bind_generation_raw(crate::session::write_conn(access), name)
}

pub fn bind_generation_if_current(
    access: &(impl crate::session::SourceWriteAccess + ?Sized),
    expected: &str,
    name: &str,
) -> DbResult<()> {
    bind_generation_if_current_raw(crate::session::write_conn(access), expected, name)
}

pub fn generation_name(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
) -> DbResult<String> {
    if let Some(store) = access.read_store_override() {
        return store
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
            .ok_or_else(|| DbError::System("source generation name is invalid".into()));
    }
    generation_name_raw(crate::session::read_conn(access))
}

pub fn bound_source_generation_root(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
    expected_source: &DataSourceId,
) -> DbResult<PathBuf> {
    super::identity::require_owner(crate::session::read_conn(access), &expected_source.0)?;
    if let Some(store) = access.read_store_override() {
        return Ok(store.path().to_path_buf());
    }
    bound_source_generation_root_raw(crate::session::read_conn(access), expected_source)
}
