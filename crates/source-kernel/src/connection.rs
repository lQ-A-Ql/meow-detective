//! Case-scoped database connection helpers.
//!
//! This module centralizes opening SQLite case databases so that the Tauri
//! command layer does not directly depend on `persistence_sqlite` for
//! connection management.

use std::path::{Path, PathBuf};

pub use persistence_sqlite::connection::{
    open_existing as open_existing_case_db, open_existing_case_read_only,
};
use rusqlite::Connection;

/// Canonical SQLite case control database filename inside a case workspace root.
pub const CASE_DB_FILE_NAME: &str = "app.db";

/// Resolve the canonical SQLite case control database path for `case_root`.
pub fn case_db_path(case_root: &Path) -> PathBuf {
    case_root.join(CASE_DB_FILE_NAME)
}

/// Open (or create) the SQLite database at `path` and run all migrations.
///
/// This is a thin wrapper around `persistence_sqlite::open_or_create` so the
/// command layer can delegate connection creation through `app-services`.
pub fn open_case_db(path: &Path) -> Result<Connection, persistence_sqlite::DbError> {
    let conn = persistence_sqlite::open_or_create(path)?;
    persistence_sqlite::runner::run_all(&conn)?;
    Ok(conn)
}
