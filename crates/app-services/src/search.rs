//! Named application capabilities for search.

pub use crate::search_service::{
    clear_case_file_search_cache, clear_source_file_search_cache, search_files_for_case,
    search_files_for_case_cursor, search_files_request_for_case, SearchError,
};

pub use crate::content_index_service::{build, ContentIndexError};

pub use crate::content_index_service::coverage::{
    get as content_index_coverage, get_current as current_content_index_coverage,
};
pub use crate::search_service::publication::{is_current, resolve, PublishedSearchInput};
