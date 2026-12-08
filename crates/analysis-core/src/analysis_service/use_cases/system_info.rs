use std::path::Path;

use domain::analysis_query::AnalysisSystemInfoDto;
use domain::{CaseId, DataSourceId};
use rusqlite::Connection;

use super::source::open_ready_analysis_source_read_only;
use crate::analysis_service::{
    extract_system_info_for_case, validate_analysis_categories, AnalysisServiceError,
};
use evidence_access::file_service::SourceReadContext;

use super::runtime::AnalysisSourceReadRuntime;

pub fn get_source_system_info(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    runtime: &AnalysisSourceReadRuntime,
) -> Result<AnalysisSystemInfoDto, AnalysisServiceError> {
    let source =
        open_ready_analysis_source_read_only(case_conn, case_root, case_id, data_source_id)?;
    validate_analysis_categories(source.platform, &["Registry"])?;
    let scope = super::source::catalog_scope(case_conn, case_root, case_id, data_source_id)?;
    let mut source_reader = runtime.bind(
        SourceReadContext::new_bound(&source.connection, case_conn, case_root, scope)
            .map_err(|error| AnalysisServiceError::Read(error.to_string()))?,
    );
    Ok(extract_system_info_for_case(
        &source.connection,
        |file_id, max_bytes| source_reader.read_file_header_by_id(file_id, max_bytes),
    ))
}
