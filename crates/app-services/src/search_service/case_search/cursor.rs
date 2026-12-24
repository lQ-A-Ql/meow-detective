use std::path::Path;

use ::search::FileSearchAfterKey;
use domain::{
    file_catalog::FileSortDirection,
    file_search::{SearchFileHit, SearchFileResultPage, SearchFilesRequest},
    structure::canonical_blake3,
};
use infrastructure::paging::{decode_opaque_cursor, encode_opaque_cursor};
use persistence_sqlite::CaseReadAccess;
use serde::{Deserialize, Serialize};

use super::{
    buffer::SourceBuffer, current_sources, file_search_options, merge::MergeHeap, SearchSource,
};
use crate::search_service::SearchError;

const CURSOR_KIND: &str = "case-file-search-v6";
const MAX_CURSOR_SOURCES: usize = 128;
const MAX_CURSOR_FILE_ID_BYTES: usize = 2048;
const MAX_CURSOR_SORT_VALUE_BYTES: usize = 4096;

pub(super) fn search_files_for_case_cursor(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    request: &SearchFilesRequest,
) -> Result<SearchFileResultPage, SearchError> {
    let start = std::time::Instant::now();
    let decoded = request
        .cursor
        .as_deref()
        .map(decode_cursor)
        .transpose()?
        .map(|payload| validate_cursor(payload, case_id, request))
        .transpose()?;
    let source_set = current_sources(case_conn, case_root, case_id, request)?;
    let sources_blake3 = validate_source_set(decoded.as_ref(), &source_set.sources)?;
    let options = file_search_options(request);
    let fetch_limit = request.limit as usize;
    let mut sessions = open_source_sessions(source_set.sources, decoded.as_ref(), fetch_limit)?;
    let total = sessions
        .iter()
        .map(|source| source.state.total_count)
        .fold(0u64, u64::saturating_add);
    let available = total;
    let consumed = decoded.as_ref().map_or(0, |payload| payload.consumed);
    validate_window(decoded.as_ref(), total, available, consumed)?;
    let mut heap = MergeHeap::new(options.sort_direction);
    for (index, source) in sessions.iter().enumerate() {
        if let Some((sort, id)) = source.front_key() {
            heap.push(index, sort, id);
        }
    }
    let mut items = Vec::with_capacity(fetch_limit);
    while items.len() < fetch_limit && consumed.saturating_add(items.len() as u64) < available {
        let Some(source_index) = heap.pop() else {
            return Err(SearchError::Index(
                "search cursor exhausted before reaching its stable result count".to_string(),
            ));
        };
        items.push(sessions[source_index].pop_materialized()?);
        if let Some((sort, id)) = sessions[source_index].front_key() {
            heap.push(source_index, sort, id);
        }
    }
    let next_consumed = consumed.saturating_add(items.len() as u64);
    for source in &sessions {
        source.buffer.validate()?;
    }
    let next_cursor = if next_consumed < available {
        Some(encode_cursor(SearchCursorPayload {
            kind: CURSOR_KIND.to_string(),
            case_id: case_id.0.clone(),
            request_blake3: decoded
                .map(|payload| payload.request_blake3)
                .unwrap_or_else(|| request_blake3(request)),
            sources_blake3,
            consumed: next_consumed,
            total,
            available,
            sources: sessions.into_iter().map(|source| source.state).collect(),
        })?)
    } else {
        None
    };
    Ok(SearchFileResultPage {
        total,
        available,
        truncated: available < total,
        took_ms: start.elapsed().as_millis() as u64,
        items,
        coverage: source_set.coverage,
        next_cursor,
    })
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SearchCursorPayload {
    kind: String,
    case_id: String,
    request_blake3: String,
    sources_blake3: String,
    consumed: u64,
    total: u64,
    available: u64,
    sources: Vec<SearchSourceCursor>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchSourceCursor {
    #[serde(rename = "n")]
    total_count: u64,
    #[serde(rename = "a", skip_serializing_if = "Option::is_none")]
    after: Option<(String, String)>,
}

#[derive(Clone, Copy, Serialize)]
struct SourceIdentity<'a> {
    case_id: &'a str,
    source_id: &'a str,
    revision: u64,
    catalog_generation: &'a str,
    index_generation: &'a str,
    schema_version: u32,
    snapshot_opstamp: u64,
}

struct SourceCursorSession {
    state: SearchSourceCursor,
    buffer: SourceBuffer,
}

fn open_source_sessions(
    sources: Vec<SearchSource>,
    cursor: Option<&SearchCursorPayload>,
    limit: usize,
) -> Result<Vec<SourceCursorSession>, SearchError> {
    sources
        .into_iter()
        .enumerate()
        .map(|(index, source)| {
            let expected = cursor.map(|payload| &payload.sources[index]);
            let mut state = SearchSourceCursor {
                total_count: 0,
                after: expected.and_then(|state| state.after.clone()),
            };
            let buffer = SourceBuffer::new(
                source,
                state
                    .after
                    .as_ref()
                    .map(|(sort_value, file_id)| FileSearchAfterKey {
                        sort_value: sort_value.clone(),
                        file_id: file_id.clone(),
                    }),
                expected.map(|state| state.total_count),
                limit,
            )?;
            if expected.is_some_and(|state| state.total_count != buffer.total) {
                return Err(stale_cursor("a source result count changed"));
            }
            state.total_count = buffer.total;
            Ok(SourceCursorSession { state, buffer })
        })
        .collect()
}

impl SourceCursorSession {
    fn front_key(&self) -> Option<(&str, &str)> {
        self.buffer.front_key()
    }

    fn pop_materialized(&mut self) -> Result<SearchFileHit, SearchError> {
        let hit = self.buffer.take(true)?.ok_or_else(|| {
            SearchError::Index("search merge selected an empty source cursor".to_owned())
        })?;
        self.state.after = self
            .buffer
            .after
            .as_ref()
            .map(|after| (after.sort_value.clone(), after.file_id.clone()));
        Ok(hit)
    }
}

fn validate_cursor(
    payload: SearchCursorPayload,
    case_id: &domain::CaseId,
    request: &SearchFilesRequest,
) -> Result<SearchCursorPayload, SearchError> {
    if payload.kind != CURSOR_KIND
        || payload.case_id != case_id.0
        || payload.request_blake3 != request_blake3(request)
    {
        return Err(stale_cursor(
            "the cursor does not match this search request",
        ));
    }
    if payload.sources_blake3.len() != 64
        || !payload
            .sources_blake3
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
        || payload.sources.len() > MAX_CURSOR_SOURCES
        || payload.sources.iter().any(|source| {
            source.after.as_ref().is_some_and(|(sort_value, file_id)| {
                file_id.is_empty()
                    || file_id.len() > MAX_CURSOR_FILE_ID_BYTES
                    || sort_value.len() > MAX_CURSOR_SORT_VALUE_BYTES
            })
        })
    {
        return Err(SearchError::InvalidInput(
            "search cursor contains invalid bounded state".to_string(),
        ));
    }
    Ok(payload)
}

fn validate_source_set(
    cursor: Option<&SearchCursorPayload>,
    sources: &[SearchSource],
) -> Result<String, SearchError> {
    if sources.len() > MAX_CURSOR_SOURCES {
        return Err(SearchError::InvalidInput(
            "search cursor source limit exceeded".into(),
        ));
    }
    let identities = sources
        .iter()
        .map(|source| {
            let generation = source.input.catalog_generation();
            let revision = generation.source_revision();
            SourceIdentity {
                case_id: &revision.case_id,
                source_id: &source.data_source_id.0,
                revision: revision.revision,
                catalog_generation: generation.generation(),
                index_generation: source.session.index_generation(),
                schema_version: source.session.schema_version(),
                snapshot_opstamp: source.session.snapshot_opstamp(),
            }
        })
        .collect::<Vec<_>>();
    let digest = identity_digest(&identities)?;
    if cursor.is_some_and(|cursor| {
        cursor.sources.len() != sources.len() || cursor.sources_blake3 != digest
    }) {
        return Err(stale_cursor("the searchable source identities changed"));
    }
    Ok(digest)
}

fn identity_digest(identities: &[SourceIdentity<'_>]) -> Result<String, SearchError> {
    canonical_blake3("case-file-search-source-set-blake3-v1", identities)
        .map_err(|error| SearchError::Other(error.to_string()))
}

fn validate_window(
    cursor: Option<&SearchCursorPayload>,
    total: u64,
    available: u64,
    consumed: u64,
) -> Result<(), SearchError> {
    if consumed > available
        || cursor.is_some_and(|payload| payload.total != total || payload.available != available)
    {
        return Err(stale_cursor("the search result window changed"));
    }
    Ok(())
}

fn request_blake3(request: &SearchFilesRequest) -> String {
    let payload = serde_json::json!({
        "query": request.query,
        "matchPath": request.match_path,
        "entryType": request.entry_type.as_str(),
        "extensions": request.extensions,
        "dataSourceIds": request.data_source_ids,
        "sortKey": request.sort_key.as_str(),
        "sortDirection": match request.sort_direction { FileSortDirection::Asc => "asc", FileSortDirection::Desc => "desc" },
    });
    blake3::hash(payload.to_string().as_bytes())
        .to_hex()
        .to_string()
}

fn decode_cursor(cursor: &str) -> Result<SearchCursorPayload, SearchError> {
    decode_opaque_cursor(cursor)
        .map_err(|error| SearchError::InvalidInput(format!("invalid search cursor: {error}")))
}

fn encode_cursor(payload: SearchCursorPayload) -> Result<String, SearchError> {
    encode_opaque_cursor(&payload)
        .map_err(|error| SearchError::Other(format!("failed to encode search cursor: {error}")))
}

fn stale_cursor(reason: &str) -> SearchError {
    SearchError::InvalidInput(format!("stale search cursor: {reason}; restart the search"))
}

#[cfg(test)]
#[path = "../../../tests/unit/search_service/case_search_cursor.rs"]
mod tests;
