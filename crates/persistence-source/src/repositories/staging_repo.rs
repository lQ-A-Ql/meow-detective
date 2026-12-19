use crate::staging::session::read_conn;
use crate::staging::{StagingReadAccess, StagingSession};
use persistence_sqlite::DbResult;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

const STAGING_DIR_NAME: &str = "staging";
pub(crate) const STAGING_CACHE_SIZE_KIB: i64 = 16 * 1024;
const STAGING_MMAP_SIZE_BYTES: i64 = 64 * 1024 * 1024;

pub struct StagingRepo;

fn staging_dir(case_root: &Path, data_source_id: &str) -> PathBuf {
    case_root.join(STAGING_DIR_NAME).join(data_source_id)
}

fn enum_staging_db_path(case_root: &Path, data_source_id: &str, partition_index: usize) -> PathBuf {
    staging_dir(case_root, data_source_id).join(format!("enum_partition_{partition_index}.db"))
}

impl StagingRepo {
    pub(crate) fn open_partition(
        case_root: &Path,
        data_source_id: &str,
        partition_index: usize,
    ) -> DbResult<StagingSession> {
        let path = enum_staging_db_path(case_root, data_source_id, partition_index);
        let conn =
            open_staging_with_schema(&path, include_str!("../migrations/scripts/staging_001.sql"))?;
        let session = StagingSession::from_connection(conn);
        crate::repositories::ntfs_staging_repo::NtfsStagingRepo::ensure_schema(&session)?;
        schema::validate_enum_staging(read_conn(&session))?;
        Ok(session)
    }

    pub fn staging_db_row_count(session: &(impl StagingReadAccess + ?Sized)) -> DbResult<u64> {
        let conn = read_conn(session);
        let count: u64 =
            conn.query_row("SELECT COUNT(*) FROM file_entries", [], |row| row.get(0))?;
        Ok(count)
    }

    pub fn reset_partition_staging(session: &mut StagingSession) -> DbResult<()> {
        session.with_deferred_tx(|transaction| {
            Self::reset_catalog(transaction)?;
            read_conn(transaction).execute_batch(
                "DELETE FROM staging_meta
                 WHERE key IN ('status', 'merged',
                               'file_count', 'dir_count', 'total_size');",
            )?;
            Ok(())
        })
    }

    pub fn reset_catalog(
        session: &(impl crate::staging::StagingWriteAccess + ?Sized),
    ) -> DbResult<()> {
        crate::repositories::ntfs_staging_repo::NtfsStagingRepo::reset_layout(session)?;
        read_conn(session).execute_batch("DELETE FROM file_entries")?;
        Ok(())
    }
}

fn open_staging_with_schema(path: &Path, schema: &str) -> DbResult<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = crate::control::database::open_database(path, rusqlite::OpenFlags::default())?;
    conn.execute_batch(&format!(
        "PRAGMA page_size=8192;
         PRAGMA journal_mode=WAL;
         PRAGMA synchronous=OFF;
         PRAGMA temp_store=FILE;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=5000;
         PRAGMA cache_size=-{STAGING_CACHE_SIZE_KIB};
         PRAGMA mmap_size={STAGING_MMAP_SIZE_BYTES};
         PRAGMA locking_mode=NORMAL;"
    ))?;
    conn.execute_batch(schema)?;
    Ok(conn)
}

mod completion;
pub use completion::{EnumerationCheckpoint, EnumerationCounts};
mod metadata;
mod schema;
