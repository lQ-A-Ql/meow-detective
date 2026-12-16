use persistence_source::staging::{
    StagingReadAccess, StagingRepo, StagingSession, StagingWriteAccess,
};
use persistence_sqlite::DbResult;

/// Writer-facing staging operations.
///
/// Import orchestration owns one session per staging database. These helpers
/// deliberately operate on a caller-owned session so they cannot create
/// hidden competing writers.
pub fn staging_db_row_count(conn: &impl StagingReadAccess) -> DbResult<u64> {
    StagingRepo::staging_db_row_count(conn)
}

pub fn reset_partition_staging(conn: &mut StagingSession) -> DbResult<()> {
    StagingRepo::reset_partition_staging(conn)
}

pub fn get_staging_meta(conn: &impl StagingReadAccess, key: &str) -> DbResult<Option<String>> {
    StagingRepo::get_staging_meta(conn, key)
}

pub fn set_staging_meta(conn: &impl StagingWriteAccess, key: &str, value: &str) -> DbResult<()> {
    StagingRepo::set_staging_meta(conn, key, value)
}
