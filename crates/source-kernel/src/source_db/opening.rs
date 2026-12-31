//! Enumerates sources admitted by the ready-source policy.

use domain::DataSource;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::DataSourceStorage;
use persistence_sqlite::CaseReadAccess;

use super::ready::{validate_ready_storage, ReadySourceError};

pub fn ready_data_sources(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_id: &domain::CaseId,
) -> Result<Vec<(DataSource, DataSourceStorage)>, ReadySourceError> {
    matching_ready_sources(case_conn, case_id, |_| true)
}

fn matching_ready_sources(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_id: &domain::CaseId,
    include: impl Fn(&domain::DataSourceId) -> bool,
) -> Result<Vec<(DataSource, DataSourceStorage)>, ReadySourceError> {
    let repo = DataSourceRepo::new(case_conn);
    let mut ready = Vec::new();
    for (source, storage) in repo.find_by_case_with_storage(case_id)? {
        if include(&source.id) && storage.import_state.trim().eq_ignore_ascii_case("ready") {
            validate_ready_storage(&source.id, &storage)?;
            ready.push((source, storage));
        }
    }
    Ok(ready)
}

/// Native projections do not open a source SQL session. Verify derived catalogs
/// before their counts, facets or timeline rows can contribute to case results.
pub fn verified_ready_sources(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &domain::CaseId,
    include: impl Fn(&domain::DataSourceId) -> bool,
) -> Result<Vec<(DataSource, DataSourceStorage)>, ReadySourceError> {
    let ready = matching_ready_sources(case_conn, case_id, include)?;
    for (source, _) in &ready {
        if persistence_source::publication::CatalogProjection::for_kind(&source.kind).is_some() {
            persistence_source::publication::verify_registered_catalog(
                case_conn, case_root, case_id, &source.id,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
        }
    }
    Ok(ready)
}
