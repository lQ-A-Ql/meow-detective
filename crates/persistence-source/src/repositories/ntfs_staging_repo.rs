use crate::staging::session::read_conn;
use crate::staging::{StagingReadAccess, StagingWriteAccess};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::{params, Connection, OptionalExtension};

pub const NTFS_STAGING_LAYOUT_VERSION: &str = "ntfs-v3";
pub struct NtfsStagingRepo;
impl NtfsStagingRepo {
    pub fn is_numeric(session: &(impl StagingReadAccess + ?Sized)) -> DbResult<bool> {
        let conn = read_conn(session);
        Ok(conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='view' AND name='file_entries')",
            [],
            |row| row.get(0),
        )?)
    }

    pub fn tree_shape(
        session: &(impl StagingWriteAccess + ?Sized),
    ) -> DbResult<(i64, i64, i64, i64)> {
        let conn = read_conn(session);
        conn.execute(
            "DELETE FROM ntfs_staging_meta WHERE key='tree_validated'",
            [],
        )?;
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS ntfs_parent ON ntfs_paths(catalog_parent_record_num)",
        )?;
        let shape: (i64, i64, i64, i64) =
            conn.query_row(include_str!("ntfs_staging/tree_shape.sql"), [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
        if shape.0 > 0 && shape.1 == 1 && shape.2 == 0 && shape.3 == shape.0 {
            conn.execute(
                "INSERT OR REPLACE INTO ntfs_staging_meta(key,value) VALUES('tree_validated','1')",
                [],
            )?;
        }
        Ok(shape)
    }

    pub fn ensure_schema(session: &(impl StagingWriteAccess + ?Sized)) -> DbResult<()> {
        let conn = read_conn(session);
        let published: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='source_meta')",
            [],
            |r| r.get(0),
        )?;
        if published {
            return Err(DbError::System(
                "NTFS staging layout cannot replace a source database".into(),
            ));
        }
        conn.execute_batch("CREATE TABLE IF NOT EXISTS ntfs_staging_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)")?;
        if let Some(version) = Self::meta(session, "layout_version")? {
            if version != NTFS_STAGING_LAYOUT_VERSION {
                return Err(DbError::System(
                    "Unsupported NTFS staging layout; re-enumeration required".into(),
                ));
            }
            validate_numeric_schema(conn)?;
            return Ok(());
        }
        let unversioned: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='ntfs_entries')",
            [],
            |r| r.get(0),
        )?;
        if unversioned {
            return Err(DbError::System(
                "Unversioned NTFS facts require re-enumeration".into(),
            ));
        }
        conn.execute_batch(include_str!("ntfs_staging/schema.sql"))?;
        Self::set_meta(session, "layout_version", NTFS_STAGING_LAYOUT_VERSION)
    }
    /// IDs are projected only when the completed catalog is inspected or merged.
    pub fn begin(
        session: &(impl StagingWriteAccess + ?Sized),
        source_id: &str,
        partition: usize,
    ) -> DbResult<()> {
        let conn = read_conn(session);
        with_layout_savepoint(conn, || Self::begin_layout(session, source_id, partition))
    }
    fn begin_layout(
        session: &(impl StagingWriteAccess + ?Sized),
        source_id: &str,
        partition: usize,
    ) -> DbResult<()> {
        let conn = read_conn(session);
        Self::ensure_schema(session)?;
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM file_entries", [], |row| row.get(0))?;
        if count != 0 {
            return Err(DbError::System(
                "Cannot replace nonempty staging catalog".into(),
            ));
        }
        conn.execute_batch("DROP INDEX IF EXISTS ntfs_parent")?;
        Self::set_meta(session, "source_id", source_id)?;
        Self::set_meta(session, "partition", &partition.to_string())?;
        conn.execute_batch("DROP TABLE file_entries;")?;
        conn.execute_batch(include_str!("ntfs_staging/projection.sql"))?;
        Ok(())
    }
    pub fn reset_layout(session: &(impl StagingWriteAccess + ?Sized)) -> DbResult<()> {
        let conn = read_conn(session);
        with_layout_savepoint(conn, || Self::reset_layout_inner(session))
    }
    fn reset_layout_inner(session: &(impl StagingWriteAccess + ?Sized)) -> DbResult<()> {
        let conn = read_conn(session);
        let has_entries: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='ntfs_entries')",
            [],
            |r| r.get(0),
        )?;
        if has_entries {
            Self::ensure_schema(session)?;
        }
        let is_view: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='view' AND name='file_entries')",
            [],
            |row| row.get(0),
        )?;
        if is_view {
            conn.execute_batch("DROP VIEW file_entries;")?;
            conn.execute_batch(include_str!("../migrations/scripts/staging_001.sql"))?;
        }
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='ntfs_entries')",
            [],
            |row| row.get(0),
        )?;
        if exists {
            Self::clear(session)?;
        }
        Ok(())
    }
    pub fn set_meta(
        session: &(impl StagingWriteAccess + ?Sized),
        key: &str,
        value: &str,
    ) -> DbResult<()> {
        let conn = read_conn(session);
        conn.execute(
            "INSERT OR REPLACE INTO ntfs_staging_meta(key,value) VALUES(?1,?2)",
            params![key, value],
        )?;
        Ok(())
    }
    pub fn meta(
        session: &(impl StagingReadAccess + ?Sized),
        key: &str,
    ) -> DbResult<Option<String>> {
        let conn = read_conn(session);
        conn.query_row(
            "SELECT value FROM ntfs_staging_meta WHERE key=?1",
            [key],
            |row| row.get(0),
        )
        .optional()
        .map_err(Into::into)
    }
    pub fn clear(session: &(impl StagingWriteAccess + ?Sized)) -> DbResult<()> {
        let conn = read_conn(session);
        with_layout_savepoint(conn, || {
            Self::ensure_schema(session)?;
            conn.execute_batch("DROP INDEX IF EXISTS ntfs_parent; DELETE FROM ntfs_paths; DELETE FROM ntfs_entries; DELETE FROM ntfs_staging_meta WHERE key <> 'layout_version';")?;
            Ok(())
        })
    }
}

fn validate_numeric_schema(conn: &Connection) -> DbResult<()> {
    conn.prepare("SELECT record_num,parent_record_num,sequence_num,name,entry_type,size,ext,deleted,hidden,system,read_only,archive,encrypted,created_at,modified_at,accessed_at,changed_at FROM ntfs_entries LIMIT 0")?;
    conn.prepare("SELECT record_num,resolved_path,catalog_name,catalog_parent_record_num,resolution_status FROM ntfs_paths LIMIT 0")?;
    let valid:bool=conn.query_row("SELECT (SELECT COUNT(*)=17 FROM pragma_table_info('ntfs_entries')) AND (SELECT COUNT(*)=5 FROM pragma_table_info('ntfs_paths')) AND EXISTS(SELECT 1 FROM pragma_table_info('ntfs_entries') WHERE name='record_num' AND type='INTEGER' AND pk=1) AND EXISTS(SELECT 1 FROM pragma_table_info('ntfs_paths') WHERE name='record_num' AND type='INTEGER' AND pk=1)",[],|r|r.get(0))?;
    if !valid {
        return Err(DbError::System("Inconsistent NTFS numeric layout".into()));
    }
    Ok(())
}

fn with_layout_savepoint<T>(
    conn: &Connection,
    action: impl FnOnce() -> DbResult<T>,
) -> DbResult<T> {
    conn.execute_batch("SAVEPOINT ntfs_layout")?;
    let result = action().and_then(|value| {
        conn.execute_batch("RELEASE ntfs_layout")?;
        Ok(value)
    });
    if result.is_err() && !conn.is_autocommit() {
        // SQLITE_FULL can already have rolled back the outer transaction.
        conn.execute_batch("ROLLBACK TO ntfs_layout; RELEASE ntfs_layout")?;
    }
    result
}
