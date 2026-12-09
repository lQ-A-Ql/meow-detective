use std::path::Path;

use domain::analysis_query::EvidenceClassificationSummaryDto;
use domain::evidence_lineage::ReceiptRef;
use domain::{CaseId, DataSourceId};
use rusqlite::Connection;

use super::result_read::AnalysisResultRead;
use crate::analysis_service::{get_evidence_classification_summary, AnalysisServiceError};

pub fn get_source_evidence_summary(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
) -> Result<EvidenceClassificationSummaryDto, AnalysisServiceError> {
    let source = AnalysisResultRead::open(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        "Artifacts",
    )?;
    get_evidence_classification_summary(&source.connection, source.platform)
}
