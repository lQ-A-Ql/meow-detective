use domain::error::{ErrorCategory, ServiceErrorCategory};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use thiserror::Error;
mod open;
pub(crate) use open::database as open_database;
pub use open::ensure_sqlite_runtime_configured;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("读取操作已取消")]
    ReadCancelled,
    #[error("读取操作超过执行时间")]
    ReadTimedOut,
    #[error("source revision is no longer current")]
    SourceRevisionChanged,
    #[error("source dependency {resource:?} count {required} exceeds {limit}")]
    SourceDependencyLimit {
        resource: domain::structure::ResourceKind,
        required: u64,
        limit: u64,
    },
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Migration error: {0}")]
    Migration(String),
    #[error("{0}")]
    System(String),
}

impl From<domain::SourceScopedIdError> for DbError {
    fn from(error: domain::SourceScopedIdError) -> Self {
        Self::System(error.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbErrorCategory {
    Io,
    Timeout,
    Cancelled,
    Internal,
}

impl DbError {
    /// Whether SQLite rejected an actual commit through its registered commit hook.
    pub fn is_commit_hook_rejected(&self) -> bool {
        matches!(self, Self::Sqlite(rusqlite::Error::SqliteFailure(error, _))
            if error.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_COMMITHOOK)
    }

    pub fn is_storage_io_failure(&self) -> bool {
        matches!(self, Self::Io(_))
            || matches!(self, Self::Sqlite(rusqlite::Error::SqliteFailure(error, _))
            if matches!(error.code, rusqlite::ErrorCode::CannotOpen | rusqlite::ErrorCode::SystemIoFailure))
    }

    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Sqlite(error) if sqlite_error_is_busy(error))
    }

    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::Sqlite(rusqlite::Error::QueryReturnedNoRows))
            || matches!(self, Self::Io(error) if error.kind() == std::io::ErrorKind::NotFound)
    }

    pub fn category(&self) -> DbErrorCategory {
        match self {
            Self::ReadCancelled => DbErrorCategory::Cancelled,
            Self::ReadTimedOut => DbErrorCategory::Timeout,
            Self::Sqlite(_) | Self::Io(_) | Self::SourceRevisionChanged => DbErrorCategory::Io,
            Self::Migration(_) | Self::System(_) | Self::SourceDependencyLimit { .. } => {
                DbErrorCategory::Internal
            }
        }
    }

    pub fn code(&self) -> Option<&'static str> {
        if matches!(self, Self::SourceRevisionChanged) {
            return Some("SOURCE_REVISION_CHANGED");
        }
        matches!(self, Self::Sqlite(error) if sqlite_error_is_busy(error)).then_some("DB_BUSY")
    }

    pub fn user_message(&self) -> Option<&'static str> {
        if matches!(self, Self::SourceRevisionChanged) {
            return Some("数据源版本已经变化");
        }
        matches!(self, Self::Sqlite(error) if sqlite_error_is_busy(error))
            .then_some("数据库正在被其他任务占用，请稍后重试")
    }

    pub fn recoverable(&self) -> Option<bool> {
        matches!(self, Self::Sqlite(error) if sqlite_error_is_busy(error)).then_some(true)
    }

    pub fn suggestion(&self) -> Option<&'static str> {
        matches!(self, Self::Sqlite(error) if sqlite_error_is_busy(error))
            .then_some("请等待导入、索引或分析任务完成后重试")
    }
}

impl From<DbErrorCategory> for ErrorCategory {
    fn from(category: DbErrorCategory) -> Self {
        match category {
            DbErrorCategory::Io => Self::Io,
            DbErrorCategory::Timeout => Self::Timeout,
            DbErrorCategory::Cancelled => Self::Cancelled,
            DbErrorCategory::Internal => Self::Internal,
        }
    }
}

impl ServiceErrorCategory for DbError {
    fn category(&self) -> ErrorCategory {
        DbError::category(self).into()
    }

    fn code(&self) -> Option<&'static str> {
        DbError::code(self)
    }

    fn user_message(&self) -> Option<&'static str> {
        DbError::user_message(self)
    }

    fn recoverable(&self) -> Option<bool> {
        DbError::recoverable(self)
    }

    fn suggestion(&self) -> Option<&'static str> {
        DbError::suggestion(self)
    }
}

fn sqlite_error_is_busy(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(sqlite_error, _)
            if sqlite_error.extended_code == rusqlite::ffi::SQLITE_BUSY
                || sqlite_error.extended_code == rusqlite::ffi::SQLITE_LOCKED
                || sqlite_error.extended_code & 0xff == rusqlite::ffi::SQLITE_BUSY
                || sqlite_error.extended_code & 0xff == rusqlite::ffi::SQLITE_LOCKED
    )
}

pub type DbResult<T> = Result<T, DbError>;

/// Resolve the case root owning the database file behind `connection`.
///
/// `app.db` sits directly in the case root, while `source.db` lives at
/// `<case_root>/sources/<source_id>/source.db`. Any other database file has no
/// defined case-root layout and yields `None`.
pub(crate) fn case_root_from_connection(conn: &Connection) -> DbResult<Option<PathBuf>> {
    let database_path: String = conn.query_row(
        "SELECT file FROM pragma_database_list WHERE name = 'main'",
        [],
        |row| row.get(0),
    )?;
    let path = Path::new(&database_path);
    let root = match path.file_name().and_then(|name| name.to_str()) {
        Some(name) if name.eq_ignore_ascii_case("app.db") => path.parent(),
        Some(name) if name.eq_ignore_ascii_case("source.db") => {
            path.parent().and_then(Path::parent).and_then(Path::parent)
        }
        _ => None,
    };
    Ok(root.map(Path::to_path_buf))
}

pub(crate) fn open_or_create(path: &Path) -> DbResult<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = open::database(path, OpenFlags::default())?;
    conn.execute_batch(
        "PRAGMA busy_timeout=30000;
         PRAGMA journal_mode=WAL;
         PRAGMA foreign_keys=ON;
         PRAGMA synchronous=NORMAL;",
    )?;
    Ok(conn)
}

pub(crate) fn open_or_create_case_graph(path: &Path) -> DbResult<Connection> {
    let conn = open_or_create(path)?;
    crate::migrations::runner::run_case_graph_all(&conn)?;
    Ok(conn)
}

pub(crate) fn open_existing_case_graph_read_only(path: &Path) -> DbResult<Connection> {
    open_existing_case_read_only(path)
}

pub(crate) fn open_existing_case_read_only(path: &Path) -> DbResult<Connection> {
    crate::read_operation::ensure_active()?;
    if !path.exists() {
        return Err(DbError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("Database file not found: {}", path.display()),
        )));
    }
    let mut conn = open::database(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.execute_batch(
        "PRAGMA query_only=ON;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=30000;",
    )?;
    crate::read_operation::configure_connection(&mut conn)?;
    Ok(conn)
}

/// Open an existing database file. Returns an error if the file does not exist.
pub(crate) fn open_existing(path: &Path) -> DbResult<Connection> {
    open_existing_with_busy_timeout(path, std::time::Duration::from_secs(30))
}

pub(crate) fn open_existing_with_busy_timeout(
    path: &Path,
    timeout: std::time::Duration,
) -> DbResult<Connection> {
    if !path.exists() {
        return Err(DbError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("Database file not found: {}", path.display()),
        )));
    }
    let conn = open::database(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.busy_timeout(timeout)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA foreign_keys=ON;
         PRAGMA synchronous=NORMAL;",
    )?;
    Ok(conn)
}

pub(crate) fn open_in_memory() -> DbResult<Connection> {
    ensure_sqlite_runtime_configured();
    let conn = Connection::open_in_memory()?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    Ok(conn)
}

/// Ask SQLite to release idle cached pages across connections.
pub fn reclaim_idle_memory() -> i32 {
    // SAFETY: sqlite3_release_memory is thread-safe and only releases
    // reclaimable internal SQLite page-cache memory without invalidating live handles.
    unsafe { rusqlite::ffi::sqlite3_release_memory(i32::MAX) }
}

#[cfg(test)]
#[path = "../tests/unit/connection.rs"]
mod tests;
