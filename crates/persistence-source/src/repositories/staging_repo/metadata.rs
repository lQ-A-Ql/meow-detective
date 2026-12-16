use super::StagingRepo;
use crate::staging::session::read_conn;
use crate::staging::{StagingReadAccess, StagingWriteAccess};
use persistence_sqlite::DbResult;
use rusqlite::OptionalExtension;

impl StagingRepo {
    pub fn get_staging_meta(
        session: &impl StagingReadAccess,
        key: &str,
    ) -> DbResult<Option<String>> {
        let conn = read_conn(session);
        conn.query_row(
            "SELECT value FROM staging_meta WHERE key = ?1",
            [key],
            |row| row.get(0),
        )
        .optional()
        .map_err(Into::into)
    }
    pub fn set_staging_meta(
        session: &impl StagingWriteAccess,
        key: &str,
        value: &str,
    ) -> DbResult<()> {
        let conn = read_conn(session);
        conn.execute(
            "INSERT OR REPLACE INTO staging_meta(key,value) VALUES (?1,?2)",
            rusqlite::params![key, value],
        )?;
        Ok(())
    }
}
