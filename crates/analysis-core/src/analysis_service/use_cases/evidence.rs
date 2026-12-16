use std::path::Path;

use domain::analysis_query::EvidenceClassificationSummaryDto;
use domain::evidence_lineage::ReceiptRef;
use domain::{CaseId, DataSourceId};
use persistence_sqlite::CaseReadAccess;

use super::result_read::AnalysisResultRead;
use crate::analysis_service::{get_evidence_classification_summary, AnalysisServiceError};

pub fn get_source_evidence_summary(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
) -> Result<EvidenceClassificationSummaryDto, AnalysisServiceError> {
    let source = AnalysisResultRead::open_for_capabilities(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        &[],
    )?;
    let catalog_scope = source.catalog_scope(case_conn, case_root)?;
    let summary = get_evidence_classification_summary(&source, source.platform)?;
    catalog_scope.validate_cached()?;
    Ok(summary)
}
