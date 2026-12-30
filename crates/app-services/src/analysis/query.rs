//! Read-only analysis use cases owned by the application analysis facade.
//!
//! Keep the existing readers as the single implementation of source/receipt
//! fencing, paging, and runtime resource ownership.
use std::path::Path;

use analysis_core::analysis_service;
use domain::analysis_query::{
    KubernetesClusterSummaryDto, LinuxEvidenceEventDto, LinuxEvidenceSetListItemDto,
    LinuxEvidenceSetSummaryDto,
};
use domain::analysis_query::ExternalEvidenceSetSummaryDto;
use domain::external_evidence::ExternalEvidenceManifest;
use domain::{CaseId, DataSourceId};
use persistence_sqlite::CaseReadAccess;
use source_reconstruction::cluster_service::{self, ClusterServiceError};

pub use analysis_core::analysis_service::AnalysisSourceReadRuntime;

pub use analysis_service::{
    get_file_classification_board, get_source_android_device_info,
    get_source_android_package_summary, get_source_evidence_summary, get_source_system_info,
};

pub fn get_source_kubernetes_cluster_summary(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
) -> Result<KubernetesClusterSummaryDto, ClusterServiceError> {
    cluster_service::get_source_kubernetes_cluster_summary(
        connection, case_root, case_id, source_id,
    )
}

pub fn get_linux_evidence_set_summary(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    import_set_id: &str,
) -> Result<LinuxEvidenceSetSummaryDto, ClusterServiceError> {
    structure_runtime::get_linux_evidence_set_summary(connection, case_root, case_id, import_set_id)
}

pub fn list_linux_evidence_sets(
    connection: &(impl CaseReadAccess + ?Sized),
    case_id: &CaseId,
) -> Result<Vec<LinuxEvidenceSetListItemDto>, ClusterServiceError> {
    structure_runtime::list_linux_evidence_sets(connection, case_id)
}

pub fn register_external_evidence_manifest(
    connection: &mut persistence_sqlite::CaseWriteSession,
    case_id: &CaseId,
    manifest_json: &str,
) -> Result<ExternalEvidenceSetSummaryDto, ClusterServiceError> {
    let manifest: ExternalEvidenceManifest =
        serde_json::from_str(manifest_json).map_err(ClusterServiceError::Json)?;
    manifest
        .validate_for_case(&case_id.0)
        .map_err(|error| ClusterServiceError::InvalidInput(error.to_string()))?;
    let summary = connection
        .with_immediate_tx(|transaction| {
            persistence_sqlite::repositories::ExternalEvidenceRepo::new(transaction)
                .insert(&case_id.0, &manifest)
                .map_err(ClusterServiceError::from)
        })
        ?;
    Ok(ExternalEvidenceSetSummaryDto {
        case_id: summary.case_id,
        set_id: summary.set_id,
        provider: summary.provider.as_str().into(),
        kind: summary.kind.as_str().into(),
        state: summary.state,
        manifest_blake3: summary.manifest_blake3,
        member_count: summary.member_count,
        created_at: summary.created_at,
    })
}

pub fn list_external_evidence_sets(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &CaseId,
) -> Result<Vec<ExternalEvidenceSetSummaryDto>, ClusterServiceError> {
    persistence_sqlite::repositories::ExternalEvidenceRepo::from_session(connection)
        .list(&case_id.0)
        .map(|items| {
            items
                .into_iter()
                .map(|summary| ExternalEvidenceSetSummaryDto {
                    case_id: summary.case_id,
                    set_id: summary.set_id,
                    provider: summary.provider.as_str().into(),
                    kind: summary.kind.as_str().into(),
                    state: summary.state,
                    manifest_blake3: summary.manifest_blake3,
                    member_count: summary.member_count,
                    created_at: summary.created_at,
                })
                .collect()
        })
        .map_err(ClusterServiceError::from)
}

pub fn get_linux_evidence_events(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    import_set_id: &str,
    offset: u64,
    limit: u32,
) -> Result<Vec<LinuxEvidenceEventDto>, ClusterServiceError> {
    cluster_service::get_linux_evidence_events(
        connection,
        case_root,
        case_id,
        import_set_id,
        offset,
        limit,
    )
}
