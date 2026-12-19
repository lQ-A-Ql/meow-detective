//! Read-only analysis use cases owned by the application analysis facade.
//!
//! Keep the existing readers as the single implementation of source/receipt
//! fencing, paging, and runtime resource ownership.
use std::path::Path;

use analysis_core::analysis_service::{self, AnalysisServiceError};
use domain::analysis_query::{
    AnalysisSystemInfoDto, AndroidDeviceInfoDto, AndroidPackageSummaryDto,
    EvidenceClassificationSummaryDto, KubernetesClusterSummaryDto, LinuxEvidenceEventDto,
    LinuxEvidenceSetListItemDto, LinuxEvidenceSetSummaryDto,
};
use domain::evidence_lineage::ReceiptRef;
use domain::file_classification::FileClassificationBoard;
use domain::{CaseId, DataSourceId};
use persistence_sqlite::CaseReadAccess;
use source_reconstruction::cluster_service::{self, ClusterServiceError};

pub use analysis_core::analysis_service::AnalysisSourceReadRuntime;

pub fn get_file_classification_board(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
    magic_read_limit: u32,
    runtime: &AnalysisSourceReadRuntime,
) -> Result<FileClassificationBoard, AnalysisServiceError> {
    analysis_service::get_file_classification_board(
        connection,
        case_root,
        case_id,
        source_id,
        magic_read_limit,
        runtime,
    )
}

pub fn get_source_system_info(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
    receipt: &ReceiptRef,
    runtime: &AnalysisSourceReadRuntime,
) -> Result<AnalysisSystemInfoDto, AnalysisServiceError> {
    analysis_service::get_source_system_info(
        connection, case_root, case_id, source_id, receipt, runtime,
    )
}

pub fn get_source_android_device_info(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
    receipt: &ReceiptRef,
) -> Result<AndroidDeviceInfoDto, AnalysisServiceError> {
    analysis_service::get_source_android_device_info(
        connection, case_root, case_id, source_id, receipt,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn get_source_android_package_summary(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
    receipt: &ReceiptRef,
    offset: u64,
    limit: u32,
    runtime: &AnalysisSourceReadRuntime,
) -> Result<AndroidPackageSummaryDto, AnalysisServiceError> {
    analysis_service::get_source_android_package_summary(
        connection, case_root, case_id, source_id, receipt, offset, limit, runtime,
    )
}

pub fn get_source_evidence_summary(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
    receipt: &ReceiptRef,
) -> Result<EvidenceClassificationSummaryDto, AnalysisServiceError> {
    analysis_service::get_source_evidence_summary(
        connection, case_root, case_id, source_id, receipt,
    )
}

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
