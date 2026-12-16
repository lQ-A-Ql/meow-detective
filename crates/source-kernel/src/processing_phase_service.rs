//! Recovery operations for persisted data-source processing phases.

use persistence_sqlite::repositories::DataSourceProcessingPhaseRepo;
use persistence_sqlite::DbError;

const INTERRUPTED_REASON: &str = "Interrupted: application exited unexpectedly";

/// Marks phase attempts left running by the previous application process as failed.
///
/// Failed phases remain retryable and retain their attempt metadata for diagnostics.
pub fn recover_interrupted_processing_phases(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
) -> Result<usize, DbError> {
    DataSourceProcessingPhaseRepo::new(connection).recover_interrupted(INTERRUPTED_REASON)
}
