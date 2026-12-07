use crate::{evidence_lineage::EvidenceRef, file_catalog::FileSortDirection};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchEntryType {
    #[default]
    Any,
    File,
    Directory,
}

impl SearchEntryType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::File => "file",
            Self::Directory => "directory",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchSortKey {
    #[default]
    Name,
    Path,
    Size,
    ModifiedAt,
}

impl SearchSortKey {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Path => "path",
            Self::Size => "size",
            Self::ModifiedAt => "modifiedAt",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchFilesRequest {
    pub query: String,
    pub match_path: bool,
    pub entry_type: SearchEntryType,
    pub extensions: Vec<String>,
    pub data_source_ids: Vec<String>,
    pub sort_key: SearchSortKey,
    pub sort_direction: FileSortDirection,
    pub offset: u64,
    pub limit: u32,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SearchFileHit {
    pub file_id: String,
    pub data_source_id: String,
    pub data_source_name: String,
    pub name: String,
    pub path: String,
    pub entry_type: String,
    pub extension: Option<String>,
    pub size: Option<u64>,
    pub modified_at: Option<String>,
    pub deleted: bool,
    pub hidden: bool,
    pub system: bool,
    pub encrypted: bool,
    pub match_source: String,
    pub matched_sources: Vec<String>,
    pub snippet: Option<String>,
    pub evidence_ref: EvidenceRef,
}

#[derive(Debug, Clone, Default)]
pub struct SearchCoverage {
    pub ready_source_count: u32,
    pub indexed_source_count: u32,
    pub expected_entry_count: u64,
    pub indexed_entry_count: u64,
    pub missing_source_ids: Vec<String>,
    pub complete: bool,
}

#[derive(Debug, Clone)]
pub struct SearchFileResultPage {
    pub total: u64,
    pub available: u64,
    pub truncated: bool,
    pub took_ms: u64,
    pub items: Vec<SearchFileHit>,
    pub coverage: SearchCoverage,
    pub next_cursor: Option<String>,
}
