use domain::structure::RunReference;
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;

use super::JobServiceError;

pub(super) fn associate(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    job_id: &str,
) -> Result<Option<RunReference>, JobServiceError> {
    let run = StructureRunRepo::new(connection).find_by_job(job_id)?;
    Ok(run
        .as_ref()
        .map(source_kernel::structure_run_status::run_reference))
}
