use std::path::Path;

use domain::analysis_query::AnalysisSystemInfoDto;
use domain::evidence_lineage::ReceiptRef;
use domain::{CaseId, DataSourceId};
use persistence_sqlite::CaseReadAccess;

use super::result_read::AnalysisResultRead;
use crate::analysis_service::{extract_system_info_for_case, AnalysisServiceError};
use evidence_access::file_service::SourceReadContext;

use super::runtime::AnalysisSourceReadRuntime;

pub fn get_source_system_info(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    receipt: &ReceiptRef,
    runtime: &AnalysisSourceReadRuntime,
) -> Result<AnalysisSystemInfoDto, AnalysisServiceError> {
    let source = AnalysisResultRead::open(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        receipt,
        "Registry",
    )?;
    let catalog_scope = source.catalog_scope(case_conn, case_root)?;
    let mut source_reader = runtime.bind(
        SourceReadContext::new_bound(
            &source.connection,
            case_conn,
            case_root,
            catalog_scope.clone(),
        )
        .map_err(|error| AnalysisServiceError::Read(error.to_string()))?,
    );
    let mut summary = extract_system_info_for_case(&source.connection, |file_id, max_bytes| {
        source_reader.read_file_header_by_id(file_id, max_bytes)
    });
    catalog_scope.validate_cached()?;
    summary.result = Some(receipt.clone());
    Ok(summary)
}
