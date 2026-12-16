//! Narrow derived path projection, separate from parsed NTFS record facts.
use super::ntfs_staging_repo::NtfsStagingRepo;
use crate::staging::{session::read_conn, StagingReadAccess, StagingWriteAccess};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::CachedStatement;

pub struct NtfsPathWriter<'a> {
    statement: CachedStatement<'a>,
}
impl NtfsPathWriter<'_> {
    pub fn insert(
        &mut self,
        record: u64,
        path: &str,
        name: &str,
        parent: Option<u64>,
        status: u8,
    ) -> DbResult<u64> {
        Ok(self
            .statement
            .execute(rusqlite::params![record, path, name, parent, status])? as u64)
    }
}

impl NtfsStagingRepo {
    /// A path row distinguishes computed NULL parent from a missing projection.
    /// This savepoint nests inside the partition transaction and never publishes it.
    pub fn write_paths<T, E>(
        session: &(impl StagingWriteAccess + ?Sized),
        write: impl FnOnce(&mut NtfsPathWriter<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let conn = read_conn(session);
        conn.execute_batch("SAVEPOINT ntfs_paths_build")
            .map_err(DbError::from)?;
        let result = (|| {
            conn.execute_batch("DROP INDEX IF EXISTS ntfs_parent; DELETE FROM ntfs_paths; DELETE FROM ntfs_staging_meta WHERE key IN ('paths_complete','tree_validated')").map_err(DbError::from)?;
            let statement = conn.prepare_cached("INSERT INTO ntfs_paths(record_num,resolved_path,catalog_name,catalog_parent_record_num,resolution_status) VALUES(?1,?2,?3,?4,?5)").map_err(DbError::from)?;
            let value = write(&mut NtfsPathWriter { statement })?;
            conn.execute(
                "INSERT OR REPLACE INTO ntfs_staging_meta(key,value) VALUES('paths_complete','1')",
                [],
            )
            .map_err(DbError::from)?;
            conn.execute_batch("RELEASE ntfs_paths_build")
                .map_err(DbError::from)?;
            Ok(value)
        })();
        if result.is_err() && !conn.is_autocommit() {
            conn.execute_batch("ROLLBACK TO ntfs_paths_build; RELEASE ntfs_paths_build")
                .map_err(DbError::from)?;
        }
        result
    }

    pub fn validate_paths(session: &(impl StagingReadAccess + ?Sized)) -> DbResult<()> {
        let conn = read_conn(session);
        let (complete,difference,extra):(bool,i64,bool)=conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM ntfs_staging_meta WHERE key='paths_complete' AND value='1'),
            (SELECT COUNT(*) FROM ntfs_entries)-(SELECT COUNT(*) FROM ntfs_paths),
            EXISTS(SELECT 1 FROM ntfs_paths p WHERE NOT EXISTS(SELECT 1 FROM ntfs_entries f WHERE f.record_num=p.record_num))",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        if !complete || difference != 0 || extra {
            return Err(DbError::System("NTFS path projection is incomplete".into()));
        }
        Ok(())
    }

    pub fn set_size(
        session: &(impl StagingWriteAccess + ?Sized),
        record: u64,
        size: Option<u64>,
    ) -> DbResult<bool> {
        Ok(read_conn(session).execute(
            "UPDATE ntfs_entries SET size = ?1 WHERE record_num = ?2",
            rusqlite::params![size, record],
        )? > 0)
    }
}
