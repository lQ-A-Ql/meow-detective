use super::StagingRepo;
use crate::staging::StagingSession;
use persistence_sqlite::DbResult;

impl StagingRepo {
    /// Publish done only when both enumeration counters have persisted.
    pub fn complete_enum(
        session: &mut StagingSession,
        file_count: u64,
        dir_count: u64,
    ) -> DbResult<()> {
        session.with_deferred_tx(|transaction| {
            Self::set_staging_meta(transaction, "file_count", &file_count.to_string())?;
            Self::set_staging_meta(transaction, "dir_count", &dir_count.to_string())?;
            Self::set_staging_meta(transaction, "status", "done")?;
            Ok(())
        })
    }
}
