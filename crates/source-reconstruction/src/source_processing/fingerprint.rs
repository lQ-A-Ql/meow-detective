use domain::DataSourceId;
use persistence_sqlite::repositories::DataSourceProcessingPhaseRepo;
use persistence_sqlite::repositories::ProcessingPhase;
use persistence_sqlite::repositories::ProcessingPhaseState;
use persistence_sqlite::DbError;

pub(super) use source_kernel::storage::PROCESSING_PHASE_VERSION;

pub(super) fn catalog_input_fingerprint(seed: &str) -> String {
    source_kernel::storage::processing_phase_fingerprint(
        seed,
        ProcessingPhase::Catalog.as_str(),
        source_kernel::storage::CATALOG_SCHEMA_DEPENDENCY,
        source_kernel::storage::CATALOG_POLICY_VERSION,
    )
}

pub fn catalog_phase_is_current(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    data_source_id: &DataSourceId,
    lineage_fingerprint: &str,
) -> Result<bool, DbError> {
    let expected_fingerprint = catalog_input_fingerprint(lineage_fingerprint);
    let record = DataSourceProcessingPhaseRepo::new(case_conn)
        .find(data_source_id, ProcessingPhase::Catalog)?;
    Ok(record.is_some_and(|record| {
        record.state == ProcessingPhaseState::Ready
            && record.version == PROCESSING_PHASE_VERSION
            && record.input_fingerprint == expected_fingerprint
    }))
}
