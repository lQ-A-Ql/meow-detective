use domain::file_search::{SearchFileResultPage, SearchFilesRequest};
use persistence_sqlite::CaseReadAccess;
use std::path::Path;

mod case_search;
mod error;
mod instrumented;
pub(crate) mod publication;
mod search_request;
pub use case_search::pool::{clear_case_file_search_cache, clear_source_file_search_cache};
pub use error::SearchError;
pub use instrumented::{
    search_files_for_case_cursor_instrumented, search_files_for_case_instrumented,
    InstrumentedFileSearchResult,
};
pub use search_request::{record_search_step, search_files_request_for_case};

pub fn search_files_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    request: &SearchFilesRequest,
) -> Result<SearchFileResultPage, SearchError> {
    case_search::search_files_for_case(case_conn, case_root, case_id, request)
}

pub fn search_files_for_case_cursor(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    request: &SearchFilesRequest,
) -> Result<SearchFileResultPage, SearchError> {
    case_search::search_files_for_case_cursor(case_conn, case_root, case_id, request)
}

#[cfg(test)]
#[path = "../tests/unit/search_service.rs"]
mod tests;
