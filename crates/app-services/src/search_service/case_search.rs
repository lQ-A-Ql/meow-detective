use std::path::Path;
use std::sync::Arc;

use super::SearchError;
use ::search::{
    FileEntryTypeFilter, FileSearchHit, FileSearchOptions, FileSearchSortDirection,
    FileSearchSortField,
};
use domain::{
    evidence_lineage::EvidenceRef,
    file_catalog::FileSortDirection,
    file_search::{
        SearchCoverage, SearchEntryType, SearchFileHit, SearchFileResultPage, SearchFilesRequest,
        SearchSortKey,
    },
    DataSourceId, FileEntryId,
};
use persistence_sqlite::CaseReadAccess;

mod buffer;
mod cursor;
mod merge;
mod offset;
pub(super) mod pool;
mod source;
use source::current_sources;

pub(super) const MAX_OFFSET_WINDOW: u64 = 100_000;

pub(super) fn search_files_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    request: &SearchFilesRequest,
) -> Result<SearchFileResultPage, SearchError> {
    persistence_source::runtime::with_read_request(|| {
        offset::query(case_conn, case_root, case_id, request)
    })
}

pub(super) fn search_files_for_case_cursor(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    request: &SearchFilesRequest,
) -> Result<SearchFileResultPage, SearchError> {
    persistence_source::runtime::with_read_request(|| {
        cursor::search_files_for_case_cursor(case_conn, case_root, case_id, request)
    })
}

pub(super) struct SearchSource {
    pub(super) data_source_id: DataSourceId,
    pub(super) data_source_name: String,
    pub(super) session: Arc<pool::CachedSession>,
    pub(super) input: super::publication::PublishedSearchInput,
    // Keep last: Rust drops fields in declaration order so `session` releases
    // its Tantivy handles before the per-directory read gate opens to writers.
    pub(super) _index_read_guard: import_core::processing::SearchIndexReadGuard,
}

pub(super) struct SearchSourceSet {
    pub(super) sources: Vec<SearchSource>,
    pub(super) coverage: SearchCoverage,
}

pub(super) fn file_search_options(request: &SearchFilesRequest) -> FileSearchOptions {
    FileSearchOptions {
        query: request.query.clone(),
        match_path: request.match_path,
        entry_type: match request.entry_type {
            SearchEntryType::Any => FileEntryTypeFilter::Any,
            SearchEntryType::File => FileEntryTypeFilter::File,
            SearchEntryType::Directory => FileEntryTypeFilter::Directory,
        },
        extensions: request.extensions.clone(),
        sort_field: match request.sort_key {
            SearchSortKey::Name => FileSearchSortField::Name,
            SearchSortKey::Path => FileSearchSortField::Path,
            SearchSortKey::Size => FileSearchSortField::Size,
            SearchSortKey::ModifiedAt => FileSearchSortField::ModifiedAt,
        },
        sort_direction: sort_direction(request.sort_direction),
    }
}

pub(super) fn sort_direction(direction: FileSortDirection) -> FileSearchSortDirection {
    match direction {
        FileSortDirection::Asc => FileSearchSortDirection::Asc,
        FileSortDirection::Desc => FileSearchSortDirection::Desc,
    }
}

pub(super) fn search_rank_order(
    left_sort: &str,
    left_file_id: &str,
    right_sort: &str,
    right_file_id: &str,
    direction: FileSearchSortDirection,
) -> std::cmp::Ordering {
    let primary = match direction {
        FileSearchSortDirection::Asc => left_sort.cmp(right_sort),
        FileSearchSortDirection::Desc => right_sort.cmp(left_sort),
    };
    primary.then_with(|| left_file_id.cmp(right_file_id))
}

pub(super) fn file_hit(
    hit: FileSearchHit,
    source: &SearchSource,
) -> Result<SearchFileHit, SearchError> {
    let evidence_ref = EvidenceRef::file(
        source.input.catalog_generation().clone(),
        FileEntryId(hit.file_id.clone()),
    )
    .map_err(|error| SearchError::InvalidInput(error.to_string()))?;
    Ok(SearchFileHit {
        data_source_id: source.data_source_id.0.clone(),
        data_source_name: source.data_source_name.clone(),
        name: hit.name,
        path: hit.path,
        entry_type: hit.entry_type,
        extension: (!hit.extension.is_empty()).then_some(hit.extension),
        size: hit.size,
        modified_at: hit.modified_at.and_then(|timestamp| {
            chrono::DateTime::<chrono::Utc>::from_timestamp_millis(timestamp)
                .map(|value| value.to_rfc3339())
        }),
        deleted: hit.deleted,
        hidden: hit.hidden,
        system: hit.system,
        encrypted: hit.encrypted,
        match_source: hit.match_source,
        matched_sources: hit.matched_sources,
        snippet: hit.snippet,
        evidence_ref,
    })
}

pub(super) fn bounded_scan_end(offset: u64, limit: u32) -> usize {
    if limit == 0 || offset >= MAX_OFFSET_WINDOW {
        return 0;
    }
    offset
        .saturating_add(u64::from(limit))
        .min(MAX_OFFSET_WINDOW) as usize
}

fn index_error(error: ::search::indexer::IndexError) -> SearchError {
    SearchError::Index(error.to_string())
}
