use persistence_sqlite::connection::DbResult;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

const STAGING_DIR_NAME: &str = "staging";
const STAGING_CACHE_SIZE_KIB: i64 = 16 * 1024;
const STAGING_MMAP_SIZE_BYTES: i64 = 64 * 1024 * 1024;

pub struct StagingRepo;

fn staging_dir(case_root: &Path, data_source_id: &str) -> PathBuf {
    case_root.join(STAGING_DIR_NAME).join(data_source_id)
}

fn enum_staging_db_path(case_root: &Path, data_source_id: &str, partition_index: usize) -> PathBuf {
    staging_dir(case_root, data_source_id).join(format!("enum_partition_{partition_index}.db"))
}

impl StagingRepo {
    pub fn open_partition_staging_conn(
        case_root: &Path,
        data_source_id: &str,
        partition_index: usize,
    ) -> DbResult<Connection> {
        let path = enum_staging_db_path(case_root, data_source_id, partition_index);
        let conn = open_staging_with_schema(
            &path,
            include_str!("../../../persistence-sqlite/src/migrations/scripts/staging_001.sql"),
        )?;
        persistence_sqlite::repositories::ntfs_staging_repo::NtfsStagingRepo::ensure_schema(&conn)?;
        schema::validate_enum_staging(&conn)?;
        Ok(conn)
    }

    pub fn staging_db_row_count(conn: &Connection) -> DbResult<u64> {
        let count: u64 =
            conn.query_row("SELECT COUNT(*) FROM file_entries", [], |row| row.get(0))?;
        Ok(count)
    }

    pub fn reset_partition_staging(conn: &Connection) -> DbResult<()> {
        let transaction = conn.unchecked_transaction()?;
        persistence_sqlite::repositories::ntfs_staging_repo::NtfsStagingRepo::reset_layout(
            &transaction,
        )?;
        transaction.execute_batch(
            "DELETE FROM file_entries;
             DELETE FROM staging_meta
              WHERE key IN ('status', 'error', 'merged', 'enum_strategy', 'mft_records',
                            'file_count', 'dir_count');",
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn merge_enum_staging_to_main(
        main_conn: &Connection,
        staging_conn: &Connection,
        data_source_id: &str,
        partition_index: usize,
        partition_name: &str,
    ) -> DbResult<u64> {
        crate::staging::merge_staging_catalog(
            main_conn,
            staging_conn,
            data_source_id,
            partition_index,
            partition_name,
        )
    }

    pub fn merge_enum_staging_to_main_in_transaction(
        main_conn: &rusqlite::Transaction<'_>,
        staging_conn: &Connection,
        data_source_id: &str,
        partition_index: usize,
        partition_name: &str,
    ) -> DbResult<u64> {
        Self::merge_enum_staging_to_main(
            main_conn,
            staging_conn,
            data_source_id,
            partition_index,
            partition_name,
        )
    }
}

fn open_staging_with_schema(path: &Path, schema: &str) -> DbResult<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = persistence_sqlite::connection::open_database(path, rusqlite::OpenFlags::default())?;
    conn.execute_batch(&format!(
        "PRAGMA page_size=8192;
         PRAGMA journal_mode=WAL;
         PRAGMA synchronous=OFF;
         PRAGMA temp_store=MEMORY;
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
mod metadata;
mod schema;
