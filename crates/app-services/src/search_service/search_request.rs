//! Orchestration for the `search_files_request` use case: pick the cursor or
//! offset search path and report the performance sample.

use domain::file_search::{SearchFileResultPage, SearchFilesRequest};
use domain::import::PerformanceReport;
use persistence_sqlite::CaseReadAccess;
use std::path::Path;

use super::instrumented::{
    search_files_for_case_cursor_instrumented, search_files_for_case_instrumented,
};
use super::SearchError;

/// Execute a file search request against an active case.
///
/// Cursor continuations and first pages (`offset == 0`) use the cursor search
/// path; later offsets use the plain offset path. The performance report is
/// handed to `on_performance_report` after a successful read-only search.
pub fn search_files_request_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    request: &SearchFilesRequest,
    on_performance_report: impl FnOnce(&PerformanceReport),
) -> Result<SearchFileResultPage, SearchError> {
    let result = if request.cursor.is_some() || request.offset == 0 {
        search_files_for_case_cursor_instrumented(case_conn, case_root, case_id, request)
    } else {
        search_files_for_case_instrumented(case_conn, case_root, case_id, request)
    }?;
    on_performance_report(&result.performance_report);
    Ok(result.page)
}

#[cfg(test)]
#[path = "../../tests/unit/search_service/search_request.rs"]
mod tests;
