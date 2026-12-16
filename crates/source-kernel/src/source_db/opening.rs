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
    let repo = DataSourceRepo::new(case_conn);
    let mut ready = Vec::new();
    for source in repo.find_by_case(case_id)? {
        let storage = repo
            .find_storage(&source.id)?
            .ok_or_else(|| ReadySourceError::NotFound {
                case_id: case_id.0.clone(),
                data_source_id: source.id.0.clone(),
            })?;
        if storage.import_state.trim().eq_ignore_ascii_case("ready") {
            validate_ready_storage(&source.id, &storage)?;
            ready.push((source, storage));
        }
    }
    Ok(ready)
}
