use rusqlite::{Connection, OpenFlags};
use std::path::Path;

pub(crate) fn database(path: &Path, flags: OpenFlags) -> super::DbResult<Connection> {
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
