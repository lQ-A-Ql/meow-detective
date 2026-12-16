//! SQLite connection mechanics owned by the source-control store.
use persistence_sqlite::{DbError, DbResult};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

pub(crate) fn open_database(path: &Path, flags: OpenFlags) -> DbResult<Connection> {
    #[cfg(windows)]
    {
        let parent = path
            .parent()
            .ok_or_else(|| DbError::System("Database directory is missing".into()))?;
        let filename = path
            .file_name()
            .ok_or_else(|| DbError::System("Database filename is missing".into()))?;
        let directory = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        let absolute = std::fs::canonicalize(directory)?.join(filename);
        Ok(Connection::open_with_flags_and_vfs(
            absolute,
            flags,
            "win32-longpath",
        )?)
    }
    #[cfg(not(windows))]
    {
        Ok(Connection::open_with_flags(path, flags)?)
    }
}

pub(crate) fn open_or_create(path: &Path) -> DbResult<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = open_database(path, OpenFlags::default())?;
    configure_write(&conn)?;
    crate::migrations::runner::run_source_all(&conn)?;
    Ok(conn)
}

pub(crate) fn open_existing(path: &Path) -> DbResult<Connection> {
    let conn = open_database(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    configure_write(&conn)?;
    Ok(conn)
}

pub(crate) fn open_read_only(path: &Path) -> DbResult<Connection> {
    persistence_sqlite::read_operation::ensure_active()?;
    if !path.exists() {
        return Err(DbError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("Database file not found: {}", path.display()),
        )));
    }
    let mut conn = open_database(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.execute_batch("PRAGMA query_only=ON; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=30000;")?;
    conn.progress_handler(
        1000,
        Some(|| persistence_sqlite::read_operation::ensure_active().is_err()),
    )?;
    conn.busy_handler(Some(read_busy))?;
    Ok(conn)
}

fn read_busy(attempt: i32) -> bool {
    if attempt >= 6000 || persistence_sqlite::read_operation::ensure_active().is_err() {
        return false;
    }
    std::thread::sleep(std::time::Duration::from_millis(5));
    persistence_sqlite::read_operation::ensure_active().is_ok()
}

fn configure_write(conn: &Connection) -> DbResult<()> {
    conn.execute_batch("PRAGMA busy_timeout=30000; PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;")?;
    Ok(())
}

pub(crate) fn case_root_from_connection(conn: &Connection) -> DbResult<Option<PathBuf>> {
    let path: String = conn.query_row(
        "SELECT file FROM pragma_database_list WHERE name = 'main'",
        [],
        |row| row.get(0),
    )?;
    let path = Path::new(&path);
    let root = match path.file_name().and_then(|name| name.to_str()) {
        Some(name) if name.eq_ignore_ascii_case("source.db") => {
            path.parent().and_then(Path::parent).and_then(Path::parent)
        }
        _ => None,
    };
    Ok(root.map(Path::to_path_buf))
}
