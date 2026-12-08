use domain::{file_catalog::FileSortDirection, file_search as model};
use prost::Message;

use crate::{
    proto::meow::{evidence::v1 as evidence, search::v1 as wire},
    CommandError,
};

pub fn request_schema() -> serde_json::Value {
    crate::mcp_files::schema(include_str!(
        "../schema/meow/search/v1/search.SearchFilesRequest.schema.json"
    ))
}

pub fn page_schema() -> serde_json::Value {
    crate::mcp_files::schema(include_str!(
        "../schema/meow/search/v1/search.SearchFileResultPage.schema.json"
    ))
}

pub fn request(value: wire::SearchFilesRequest) -> Result<model::SearchFilesRequest, CommandError> {
    let query = value.query.trim().to_owned();
    if query.chars().count() > 1000
        || value.extensions.len() > 32
        || value.data_source_ids.len() > 64
    {
        return Err(CommandError::invalid_input(
            "search request exceeds its limits",
        ));
    }
    let extensions = value
        .extensions
        .into_iter()
        .map(|extension| {
            let extension = extension.trim().trim_start_matches('.').to_owned();
            if extension.is_empty()
                || extension.len() > 32
                || !extension
                    .chars()
                    .all(|character| character.is_alphanumeric() || matches!(character, '-' | '_'))
            {
                return Err(CommandError::invalid_input(
                    "invalid search extension filter",
                ));
            }
            Ok(extension)
        })
        .collect::<Result<_, _>>()?;
    if value.data_source_ids.iter().any(|source| {
        source.is_empty()
            || source.len() > 256
            || !source
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    }) {
        return Err(CommandError::invalid_input(
            "search dataSourceId is invalid",
        ));
    }
    let limit = value.limit.unwrap_or(50);
    if !(1..=500).contains(&limit) {
        return Err(CommandError::invalid_input(
            "search limit must be between 1 and 500",
        ));
    }
    if let Some(cursor) = &value.cursor {
        infrastructure::paging::validate_opaque_cursor(cursor)
            .map_err(|error| CommandError::invalid_input(error.to_string()))?;
        if value.offset != 0 {
            return Err(CommandError::invalid_input(
                "offset must be zero when cursor is provided",
            ));
        }
    }
    Ok(model::SearchFilesRequest {
        query,
        match_path: value.match_path,
        entry_type: match wire::SearchEntryType::try_from(value.entry_type) {
            Ok(wire::SearchEntryType::Unspecified | wire::SearchEntryType::Any) => {
                model::SearchEntryType::Any
            }
            Ok(wire::SearchEntryType::File) => model::SearchEntryType::File,
            Ok(wire::SearchEntryType::Directory) => model::SearchEntryType::Directory,
            Err(_) => return Err(CommandError::invalid_input("search entry type is invalid")),
        },
        extensions,
        data_source_ids: value.data_source_ids,
        sort_key: match wire::SearchSortKey::try_from(value.sort_key) {
            Ok(wire::SearchSortKey::Unspecified | wire::SearchSortKey::Name) => {
                model::SearchSortKey::Name
            }
            Ok(wire::SearchSortKey::Path) => model::SearchSortKey::Path,
            Ok(wire::SearchSortKey::Size) => model::SearchSortKey::Size,
            Ok(wire::SearchSortKey::ModifiedAt) => model::SearchSortKey::ModifiedAt,
            Err(_) => return Err(CommandError::invalid_input("search sort key is invalid")),
        },
        sort_direction: match evidence::FileSortDirection::try_from(value.sort_direction) {
            Ok(evidence::FileSortDirection::Unspecified | evidence::FileSortDirection::Asc) => {
                FileSortDirection::Asc
            }
            Ok(evidence::FileSortDirection::Desc) => FileSortDirection::Desc,
            Err(_) => {
                return Err(CommandError::invalid_input(
                    "search sort direction is invalid",
                ))
            }
        },
        offset: value.offset,
        limit,
        cursor: value.cursor,
    })
}

fn hit(value: model::SearchFileHit) -> Result<wire::SearchFileHit, CommandError> {
    Ok(wire::SearchFileHit {
        file_id: value.file_id,
        data_source_id: value.data_source_id,
        data_source_name: value.data_source_name,
        name: value.name,
        path: value.path,
        entry_type: value.entry_type,
        extension: value.extension,
        size: value.size,
        modified_at: value.modified_at,
        deleted: value.deleted,
        hidden: value.hidden,
        system: value.system,
        encrypted: value.encrypted,
        match_source: value.match_source,
        matched_sources: value.matched_sources,
        snippet: value.snippet,
        evidence_ref: Some(
            crate::evidence_reference::to_proto(&value.evidence_ref)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
    })
}

pub fn page(
    value: model::SearchFileResultPage,
) -> Result<wire::SearchFileResultPage, CommandError> {
    Ok(wire::SearchFileResultPage {
        total: value.total,
        available: value.available,
        truncated: value.truncated,
        took_ms: value.took_ms,
        items: value.items.into_iter().map(hit).collect::<Result<_, _>>()?,
        coverage: Some(wire::SearchCoverage {
            ready_source_count: value.coverage.ready_source_count,
            indexed_source_count: value.coverage.indexed_source_count,
            expected_entry_count: value.coverage.expected_entry_count,
            indexed_entry_count: value.coverage.indexed_entry_count,
            missing_source_ids: value.coverage.missing_source_ids,
            complete: value.coverage.complete,
        }),
        next_cursor: value.next_cursor,
    })
}

pub fn response(result: Result<model::SearchFileResultPage, CommandError>) -> Vec<u8> {
    use wire::search_files_response::Result;
    wire::SearchFilesResponse {
        result: Some(match result.and_then(page) {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
