use super::StagingRepo;
use crate::staging::session::read_conn;
use crate::staging::{StagingReadAccess, StagingSession};
use persistence_sqlite::{DbError, DbResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnumerationCounts {
    pub file_count: u64,
    pub dir_count: u64,
    pub total_size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnumerationCheckpoint {
    Incomplete,
    Failed,
    Done(EnumerationCounts),
}

impl StagingRepo {
    /// Publish the checkpoint and its complete counters in one transaction.
    pub fn complete_enum(session: &mut StagingSession, counts: EnumerationCounts) -> DbResult<()> {
        session.with_deferred_tx(|transaction| {
            Self::set_staging_meta(transaction, "file_count", &counts.file_count.to_string())?;
            Self::set_staging_meta(transaction, "dir_count", &counts.dir_count.to_string())?;
            Self::set_staging_meta(transaction, "total_size", &counts.total_size.to_string())?;
            Self::set_staging_meta(transaction, "status", "done")?;
            Ok(())
        })
    }

    pub fn enumeration_checkpoint(
        session: &impl StagingReadAccess,
    ) -> DbResult<EnumerationCheckpoint> {
        let (status, files, dirs, size): (
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ) = read_conn(session).query_row(
            "SELECT (SELECT value FROM staging_meta WHERE key='status'),
                        (SELECT value FROM staging_meta WHERE key='file_count'),
                        (SELECT value FROM staging_meta WHERE key='dir_count'),
                        (SELECT value FROM staging_meta WHERE key='total_size')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        Ok(match status.as_deref() {
            Some("done") => EnumerationCheckpoint::Done(EnumerationCounts {
                file_count: count("file_count", files)?,
                dir_count: count("dir_count", dirs)?,
                total_size: count("total_size", size)?,
            }),
            Some("failed") => EnumerationCheckpoint::Failed,
            _ => EnumerationCheckpoint::Incomplete,
        })
    }
}

fn count(key: &str, value: Option<String>) -> DbResult<u64> {
    value.and_then(|value| value.parse().ok()).ok_or_else(|| {
        DbError::System(format!(
            "Invalid completed enumeration checkpoint counter: {key}"
        ))
    })
}
