use domain::source_query::DataSourceSummary;
use domain::structure::RunReference;
use domain::CaseId;
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use persistence_sqlite::CaseReadAccess;

use super::FileServiceError;

pub(super) fn enrich(
    connection: &(impl CaseReadAccess + ?Sized),
    case: &CaseId,
    sources: &mut [DataSourceSummary],
) -> Result<(), FileServiceError> {
    let runs = StructureRunRepo::new(connection);
    for source in sources {
        source.structure_run = runs
            .find_latest_for_source(&case.0, &source.id)?
            .as_ref()
            .map(|run| RunReference {
                case_id: case.0.clone(),
                run_id: run.registration.owner.key.run_id.clone(),
                attempt_id: run.registration.owner.attempt_id.clone(),
                state: run.state,
            });
    }
    Ok(())
}
