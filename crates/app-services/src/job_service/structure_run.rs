use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use transport::dto::StructureRunSubmissionResultDto;

use super::JobServiceError;

pub(super) fn associate(
    connection: &rusqlite::Connection,
    job_id: &str,
) -> Result<Option<StructureRunSubmissionResultDto>, JobServiceError> {
    let run = StructureRunRepo::new(connection).find_by_job(job_id)?;
    Ok(run.map(|record| StructureRunSubmissionResultDto {
        run_id: record.registration.owner.key.run_id,
        attempt_id: record.registration.owner.attempt_id,
        state: structure_runtime::structure_run_query_service::project_run_state(record.state),
    }))
}
