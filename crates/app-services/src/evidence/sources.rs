use domain::source_query::{DataSourceSummary, RecentObject};
use domain::CaseId;
use evidence_access::file_service;

pub fn recent(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
) -> Result<Vec<RecentObject>, file_service::FileServiceError> {
    file_service::get_recent_objects_for_case(connection, case_root, case_id)
}

pub fn sources(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
) -> Result<Vec<DataSourceSummary>, file_service::FileServiceError> {
    file_service::get_data_sources_for_case(connection, case_root, case_id)
}

pub fn rename(
    connection: &mut persistence_sqlite::CaseWriteSession,
    data_source_id: &str,
    name: &str,
) -> Result<(), file_service::FileServiceError> {
    connection.with_immediate_tx(|transaction| {
        file_service::rename_data_source_real(transaction, data_source_id, name)
    })
}
