//! Named application capabilities for search.

pub use crate::search_service::{
    clear_case_file_search_cache, clear_source_file_search_cache, record_search_step,
    search_files_for_case, search_files_for_case_cursor, search_files_for_case_cursor_instrumented,
    search_files_for_case_instrumented, search_files_request_for_case,
    InstrumentedFileSearchResult, SearchError,
};

pub use crate::content_index_service::{build, ContentIndexError};

pub use crate::content_index_service::coverage::{
    get as content_index_coverage, get_current as current_content_index_coverage,
};
pub use crate::search_service::publication::{is_current, resolve, PublishedSearchInput};
