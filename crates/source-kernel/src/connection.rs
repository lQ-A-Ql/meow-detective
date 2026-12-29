//! Case-scoped persistence sessions shared with application services.

use std::path::{Path, PathBuf};

use persistence_sqlite::{CaseReadSession, CaseWriteSession, DbResult};

/// Canonical case control database filename inside a case workspace root.
pub const CASE_DB_FILE_NAME: &str = "app.db";

/// Resolve the canonical case control database path for `case_root`.
pub fn case_db_path(case_root: &Path) -> PathBuf {
    case_root.join(CASE_DB_FILE_NAME)
}

/// Open or create a writable case session and apply its owned migrations.
#[cfg(feature = "test-fixtures")]
pub fn open_case_db(path: &Path) -> DbResult<CaseWriteSession> {
    let session = CaseWriteSession::open_or_create(path)?;
    session.run_migrations()?;
    Ok(session)
}

pub fn open_existing_case_db(path: &Path) -> DbResult<CaseWriteSession> {
    CaseWriteSession::open_existing(path)
}

pub fn open_existing_case_read_only(path: &Path) -> DbResult<CaseReadSession> {
    CaseReadSession::open(path)
}
