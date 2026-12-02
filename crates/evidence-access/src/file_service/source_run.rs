use domain::CaseId;
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use rusqlite::Connection;
use transport::dto::DataSourceSummaryDto;

use super::FileServiceError;

pub(super) fn enrich(
    connection: &Connection,
    case: &CaseId,
    sources: &mut [DataSourceSummaryDto],
) -> Result<(), FileServiceError> {
    let runs = StructureRunRepo::new(connection);
    for source in sources {
        source.structure_run = runs
            .find_latest_for_source(&case.0, &source.id)?
            .as_ref()
            .map(source_kernel::structure_run_status::run_reference);
    }
    Ok(())
}
