use domain::DataSourceId;
use persistence_sqlite::{
    repositories::processing_phase_repo::{
        DataSourceProcessingPhaseRepo, ProcessingPhase, ProcessingPhaseState,
    },
    DbError,
};

const SOURCE_SCHEMA_016: &str = "source_016_file_partition_index";
pub(super) use source_kernel::derived_source_catalog::PROCESSING_PHASE_VERSION;

pub(crate) fn phase_input_fingerprint(seed: &str, phase: ProcessingPhase) -> String {
    phase_input_fingerprint_with_contract(
        seed,
        phase,
        phase_schema_dependency(phase),
        phase_policy_version(phase),
    )
}

pub(super) fn phase_input_fingerprint_with_contract(
    seed: &str,
    phase: ProcessingPhase,
    schema_dependency: &str,
    policy_version: &str,
) -> String {
    source_kernel::derived_source_catalog::processing_phase_fingerprint(
        seed,
        phase.as_str(),
        schema_dependency,
        policy_version,
    )
}

pub(crate) fn phase_policy_version(phase: ProcessingPhase) -> &'static str {
    match phase {
        ProcessingPhase::Catalog => source_kernel::derived_source_catalog::CATALOG_POLICY_VERSION,
        ProcessingPhase::Graph => "source-file-graph-v1",
        ProcessingPhase::Platform => "registered-platform-v1",
        ProcessingPhase::Artifacts => {
            analysis_core::analysis_service::analysis_extraction_policy_identity()
        }
        ProcessingPhase::Timeline => "macb-only-timeline-v2",
        ProcessingPhase::Search => "complete-file-metadata-index-v3",
    }
}

pub(super) fn phase_schema_dependency(phase: ProcessingPhase) -> &'static str {
    match phase {
        ProcessingPhase::Catalog => {
            source_kernel::derived_source_catalog::CATALOG_SCHEMA_DEPENDENCY
        }
        ProcessingPhase::Graph
        | ProcessingPhase::Platform
        | ProcessingPhase::Artifacts
        | ProcessingPhase::Timeline
        | ProcessingPhase::Search => SOURCE_SCHEMA_016,
    }
}

pub fn catalog_phase_is_current(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    data_source_id: &DataSourceId,
    lineage_fingerprint: &str,
) -> Result<bool, DbError> {
    let expected_fingerprint =
        phase_input_fingerprint(lineage_fingerprint, ProcessingPhase::Catalog);
    let record = DataSourceProcessingPhaseRepo::new(case_conn)
        .find(data_source_id, ProcessingPhase::Catalog)?;
    Ok(record.is_some_and(|record| {
        record.state == ProcessingPhaseState::Ready
            && record.version == PROCESSING_PHASE_VERSION
            && record.input_fingerprint == expected_fingerprint
    }))
}
