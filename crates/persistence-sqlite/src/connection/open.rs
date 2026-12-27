use rusqlite::{Connection, OpenFlags};
use std::path::Path;

pub fn ensure_sqlite_runtime_configured() {
    static CONFIGURED: std::sync::Once = std::sync::Once::new();
    CONFIGURED.call_once(|| {
        // SAFETY: Disabling `SQLITE_CONFIG_MEMSTATUS` turns off SQLite's
        // process-global allocator-statistics mutex (`SQLITE_MUTEX_STATIC_MEM`),
        // eliminating cross-connection malloc/free convoy contention. Calling
        // once before `sqlite3_initialize()` configures the process; if SQLite
        // was already initialized elsewhere, SQLite safely returns `SQLITE_MISUSE`.
        unsafe {
            let _ = rusqlite::ffi::sqlite3_config(
                rusqlite::ffi::SQLITE_CONFIG_MEMSTATUS,
                0 as std::ffi::c_int,
            );
        }
    });
}

pub(crate) fn database(path: &Path, flags: OpenFlags) -> super::DbResult<Connection> {
    ensure_sqlite_runtime_configured();
    #[cfg(windows)]
    {
        let parent = path
            .parent()
            .ok_or_else(|| super::DbError::System("Database directory is missing".into()))?;
        let filename = path
            .file_name()
            .ok_or_else(|| super::DbError::System("Database filename is missing".into()))?;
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
