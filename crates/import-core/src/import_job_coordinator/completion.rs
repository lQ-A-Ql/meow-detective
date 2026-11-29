use super::ImportOutcome;
use persistence_sqlite::repositories::job_repo::JobRepo;
use source_kernel::connection::command_error_from_db;
use std::sync::atomic::{AtomicBool, Ordering};
use transport::CommandError;

pub(super) fn finish(
    repo: &JobRepo<'_>,
    job_id: &domain::JobId,
    cancel: &AtomicBool,
    result: Result<String, CommandError>,
) -> Result<ImportOutcome, CommandError> {
    match result {
        Ok(message) => {
            repo.complete_committed(job_id, &message)
                .map_err(command_error_from_db)?;
            Ok(ImportOutcome::Completed(message))
        }
        Err(error) if error.category == "cancelled" || cancel.load(Ordering::Acquire) => {
            repo.cancel(job_id, &error.message)
                .map_err(command_error_from_db)?;
            Ok(ImportOutcome::Cancelled(error.message))
        }
        Err(error) => {
            repo.fail(job_id, &error.message)
                .map_err(command_error_from_db)?;
            Err(error)
        }
    }
}
