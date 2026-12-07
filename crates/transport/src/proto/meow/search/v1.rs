// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchFilesRequest {
    #[prost(string, tag = "1")]
    pub query: ::prost::alloc::string::String,
    #[prost(bool, tag = "2")]
    pub match_path: bool,
    #[prost(enumeration = "SearchEntryType", tag = "3")]
    pub entry_type: i32,
    #[prost(string, repeated, tag = "4")]
    pub extensions: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "5")]
    pub data_source_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(enumeration = "SearchSortKey", tag = "6")]
    pub sort_key: i32,
    #[prost(
        enumeration = "super::super::evidence::v1::FileSortDirection",
        tag = "7"
    )]
    pub sort_direction: i32,
    #[prost(uint64, tag = "8")]
    pub offset: u64,
    #[prost(uint32, optional, tag = "9")]
    pub limit: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "10")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchFileHit {
    #[prost(string, tag = "1")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub data_source_name: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub path: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub entry_type: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "7")]
    pub extension: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "8")]
    pub size: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "9")]
    pub modified_at: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, tag = "10")]
    pub deleted: bool,
    #[prost(bool, tag = "11")]
    pub hidden: bool,
    #[prost(bool, tag = "12")]
    pub system: bool,
    #[prost(bool, tag = "13")]
    pub encrypted: bool,
    #[prost(string, tag = "14")]
    pub match_source: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "15")]
    pub matched_sources: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "16")]
    pub snippet: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "17")]
    pub evidence_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchCoverage {
    #[prost(uint32, tag = "1")]
    pub ready_source_count: u32,
    #[prost(uint32, tag = "2")]
    pub indexed_source_count: u32,
    #[prost(uint64, tag = "3")]
    pub expected_entry_count: u64,
    #[prost(uint64, tag = "4")]
    pub indexed_entry_count: u64,
    #[prost(string, repeated, tag = "5")]
    pub missing_source_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(bool, tag = "6")]
    pub complete: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchFileResultPage {
    #[prost(uint64, tag = "1")]
    pub total: u64,
    #[prost(uint64, tag = "2")]
    pub available: u64,
    #[prost(bool, tag = "3")]
    pub truncated: bool,
    #[prost(uint64, tag = "4")]
    pub took_ms: u64,
    #[prost(message, repeated, tag = "5")]
    pub items: ::prost::alloc::vec::Vec<SearchFileHit>,
    #[prost(message, optional, tag = "6")]
    pub coverage: ::core::option::Option<SearchCoverage>,
    #[prost(string, optional, tag = "7")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchFilesResponse {
    #[prost(oneof = "search_files_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<search_files_response::Result>,
}
/// Nested message and enum types in `SearchFilesResponse`.
pub mod search_files_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::SearchFileResultPage),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum SearchEntryType {
    Unspecified = 0,
    Any = 1,
    File = 2,
    Directory = 3,
}
impl SearchEntryType {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            SearchEntryType::Unspecified => "SEARCH_ENTRY_TYPE_UNSPECIFIED",
            SearchEntryType::Any => "SEARCH_ENTRY_TYPE_ANY",
            SearchEntryType::File => "SEARCH_ENTRY_TYPE_FILE",
            SearchEntryType::Directory => "SEARCH_ENTRY_TYPE_DIRECTORY",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "SEARCH_ENTRY_TYPE_UNSPECIFIED" => Some(Self::Unspecified),
            "SEARCH_ENTRY_TYPE_ANY" => Some(Self::Any),
            "SEARCH_ENTRY_TYPE_FILE" => Some(Self::File),
            "SEARCH_ENTRY_TYPE_DIRECTORY" => Some(Self::Directory),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum SearchSortKey {
    Unspecified = 0,
    Name = 1,
    Path = 2,
    Size = 3,
    ModifiedAt = 4,
}
impl SearchSortKey {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            SearchSortKey::Unspecified => "SEARCH_SORT_KEY_UNSPECIFIED",
            SearchSortKey::Name => "SEARCH_SORT_KEY_NAME",
            SearchSortKey::Path => "SEARCH_SORT_KEY_PATH",
            SearchSortKey::Size => "SEARCH_SORT_KEY_SIZE",
            SearchSortKey::ModifiedAt => "SEARCH_SORT_KEY_MODIFIED_AT",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "SEARCH_SORT_KEY_UNSPECIFIED" => Some(Self::Unspecified),
            "SEARCH_SORT_KEY_NAME" => Some(Self::Name),
            "SEARCH_SORT_KEY_PATH" => Some(Self::Path),
            "SEARCH_SORT_KEY_SIZE" => Some(Self::Size),
            "SEARCH_SORT_KEY_MODIFIED_AT" => Some(Self::ModifiedAt),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
