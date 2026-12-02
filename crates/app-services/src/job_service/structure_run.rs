use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use transport::dto::StructureRunSubmissionResultDto;

use super::JobServiceError;

pub(super) fn associate(
    connection: &rusqlite::Connection,
    job_id: &str,
) -> Result<Option<StructureRunSubmissionResultDto>, JobServiceError> {
    let run = StructureRunRepo::new(connection).find_by_job(job_id)?;
    Ok(run
        .as_ref()
        .map(source_kernel::structure_run_status::run_reference))
}
