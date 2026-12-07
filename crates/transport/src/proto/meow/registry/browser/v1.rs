// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BrowserSource {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub source_revision: ::core::option::Option<super::super::super::common::v1::SourceRevisionRef>,
    #[prost(enumeration = "HiveView", tag = "5")]
    pub view: i32,
    #[prost(string, tag = "6")]
    pub input_fingerprint: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Coverage {
    #[prost(uint64, tag = "1")]
    pub declared_count: u64,
    #[prost(uint32, tag = "2")]
    pub returned_count: u32,
    #[prost(uint32, tag = "3")]
    pub skipped_count: u32,
    #[prost(enumeration = "CoverageStatus", tag = "4")]
    pub status: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Diagnostic {
    #[prost(string, tag = "1")]
    pub code: ::prost::alloc::string::String,
    #[prost(bool, tag = "2")]
    pub recoverable: bool,
    #[prost(string, optional, tag = "3")]
    pub item_id: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HiveDescriptor {
    #[prost(string, tag = "1")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub evidence_path: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub byte_length: u64,
    #[prost(enumeration = "HiveReadState", tag = "6")]
    pub read_state: i32,
    #[prost(uint32, optional, tag = "7")]
    pub partition_index: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "8")]
    pub profile_label: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "9")]
    pub file_ref: ::core::option::Option<super::super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KeyMetadata {
    #[prost(string, tag = "1")]
    pub key_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub path: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub name: ::prost::alloc::string::String,
    #[prost(uint32, tag = "4")]
    pub cell_offset: u32,
    #[prost(uint32, tag = "5")]
    pub subkey_count: u32,
    #[prost(uint32, tag = "6")]
    pub value_count: u32,
    #[prost(enumeration = "ItemReadState", tag = "7")]
    pub read_state: i32,
    #[prost(enumeration = "OverlaySource", tag = "8")]
    pub overlay_source: i32,
    #[prost(string, optional, tag = "9")]
    pub last_write_filetime: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ValueMetadata {
    #[prost(string, tag = "1")]
    pub value_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub type_code: u32,
    #[prost(string, tag = "4")]
    pub type_name: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub byte_length: u64,
    #[prost(string, tag = "6")]
    pub preview: ::prost::alloc::string::String,
    #[prost(uint32, tag = "7")]
    pub cell_offset: u32,
    #[prost(enumeration = "ItemReadState", tag = "8")]
    pub read_state: i32,
    #[prost(enumeration = "OverlaySource", tag = "9")]
    pub overlay_source: i32,
    #[prost(enumeration = "OverlaySource", tag = "10")]
    pub data_overlay_source: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LogProvenance {
    #[prost(enumeration = "LogSlot", tag = "1")]
    pub slot: i32,
    #[prost(enumeration = "LogStatus", tag = "2")]
    pub status: i32,
    #[prost(uint32, tag = "3")]
    pub applied_entries: u32,
    #[prost(uint32, tag = "4")]
    pub applied_pages: u32,
    #[prost(string, optional, tag = "5")]
    pub file_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub evidence_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "7")]
    pub byte_length: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "8")]
    pub sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(enumeration = "LogFormat", optional, tag = "9")]
    pub format: ::core::option::Option<i32>,
    #[prost(uint32, optional, tag = "10")]
    pub first_sequence: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "11")]
    pub last_sequence: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "12")]
    pub diagnostic_code: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Recovery {
    #[prost(enumeration = "RecoveryStatus", tag = "1")]
    pub status: i32,
    #[prost(string, optional, tag = "2")]
    pub base_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, tag = "3")]
    pub base_primary_sequence: u32,
    #[prost(uint32, tag = "4")]
    pub base_secondary_sequence: u32,
    #[prost(bool, tag = "5")]
    pub base_checksum_valid: bool,
    #[prost(uint32, tag = "6")]
    pub applied_entries: u32,
    #[prost(uint32, tag = "7")]
    pub applied_pages: u32,
    #[prost(message, repeated, tag = "8")]
    pub logs: ::prost::alloc::vec::Vec<LogProvenance>,
    #[prost(string, repeated, tag = "9")]
    pub diagnostic_codes: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub result_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "11")]
    pub result_sequence: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HivePage {
    #[prost(message, optional, tag = "1")]
    pub source_revision: ::core::option::Option<super::super::super::common::v1::SourceRevisionRef>,
    #[prost(message, repeated, tag = "2")]
    pub hives: ::prost::alloc::vec::Vec<HiveDescriptor>,
    #[prost(message, optional, tag = "3")]
    pub coverage: ::core::option::Option<Coverage>,
    #[prost(message, repeated, tag = "4")]
    pub diagnostics: ::prost::alloc::vec::Vec<Diagnostic>,
    #[prost(string, optional, tag = "5")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub input_fingerprint: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HiveSession {
    #[prost(message, optional, tag = "1")]
    pub file_ref: ::core::option::Option<super::super::super::evidence::v1::EvidenceRef>,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub source: ::core::option::Option<BrowserSource>,
    #[prost(message, optional, tag = "4")]
    pub hive: ::core::option::Option<HiveDescriptor>,
    #[prost(message, optional, tag = "5")]
    pub root_key: ::core::option::Option<KeyMetadata>,
    #[prost(string, tag = "6")]
    pub expires_at: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "7")]
    pub diagnostics: ::prost::alloc::vec::Vec<Diagnostic>,
    #[prost(message, optional, tag = "8")]
    pub recovery: ::core::option::Option<Recovery>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KeyPage {
    #[prost(message, repeated, tag = "1")]
    pub keys: ::prost::alloc::vec::Vec<KeyMetadata>,
    #[prost(message, optional, tag = "2")]
    pub coverage: ::core::option::Option<Coverage>,
    #[prost(message, repeated, tag = "3")]
    pub diagnostics: ::prost::alloc::vec::Vec<Diagnostic>,
    #[prost(string, optional, tag = "4")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ValuePage {
    #[prost(message, repeated, tag = "1")]
    pub values: ::prost::alloc::vec::Vec<ValueMetadata>,
    #[prost(message, optional, tag = "2")]
    pub coverage: ::core::option::Option<Coverage>,
    #[prost(message, repeated, tag = "3")]
    pub diagnostics: ::prost::alloc::vec::Vec<Diagnostic>,
    #[prost(string, optional, tag = "4")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ValueRange {
    #[prost(string, tag = "1")]
    pub value_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub offset: u64,
    #[prost(uint64, tag = "3")]
    pub total_length: u64,
    #[prost(bytes = "vec", tag = "4")]
    pub bytes: ::prost::alloc::vec::Vec<u8>,
    #[prost(bool, tag = "5")]
    pub eof: bool,
    #[prost(enumeration = "ValueDecodeStatus", tag = "6")]
    pub decode_status: i32,
    #[prost(enumeration = "OverlaySource", tag = "7")]
    pub overlay_source: i32,
    #[prost(message, repeated, tag = "8")]
    pub diagnostics: ::prost::alloc::vec::Vec<Diagnostic>,
    #[prost(string, optional, tag = "9")]
    pub decoded_text: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchHit {
    #[prost(string, tag = "1")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub path: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub name: ::prost::alloc::string::String,
    #[prost(uint32, tag = "4")]
    pub cell_offset: u32,
    #[prost(string, tag = "5")]
    pub matched_field: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub preview: ::prost::alloc::string::String,
    #[prost(uint32, tag = "7")]
    pub key_cell_offset: u32,
    #[prost(uint32, optional, tag = "8")]
    pub value_index: ::core::option::Option<u32>,
    #[prost(uint64, optional, tag = "9")]
    pub data_offset: ::core::option::Option<u64>,
    #[prost(enumeration = "OverlaySource", tag = "10")]
    pub overlay_source: i32,
    #[prost(enumeration = "OverlaySource", tag = "11")]
    pub data_overlay_source: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchPage {
    #[prost(message, repeated, tag = "1")]
    pub hits: ::prost::alloc::vec::Vec<SearchHit>,
    #[prost(uint32, tag = "2")]
    pub scanned_keys: u32,
    #[prost(uint32, tag = "3")]
    pub scanned_values: u32,
    #[prost(uint32, tag = "4")]
    pub skipped_count: u32,
    #[prost(bool, tag = "5")]
    pub truncated: bool,
    #[prost(uint64, tag = "6")]
    pub total_matches: u64,
    #[prost(bool, tag = "7")]
    pub complete: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchLocation {
    #[prost(message, optional, tag = "1")]
    pub key: ::core::option::Option<KeyMetadata>,
    #[prost(message, optional, tag = "2")]
    pub value: ::core::option::Option<ValueMetadata>,
    #[prost(string, optional, tag = "3")]
    pub values_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListHivesRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub source: ::core::option::Option<super::super::super::common::v1::SourceRevisionRef>,
    #[prost(uint32, tag = "3")]
    pub limit: u32,
    #[prost(string, optional, tag = "4")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct OpenHiveRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub file_ref: ::core::option::Option<super::super::super::evidence::v1::EvidenceRef>,
    #[prost(enumeration = "HiveView", tag = "3")]
    pub view: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ResolveKeyRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub key_path: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListSubkeysRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub key_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "4")]
    pub limit: u32,
    #[prost(string, optional, tag = "5")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListValuesRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub key_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "4")]
    pub limit: u32,
    #[prost(string, optional, tag = "5")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadValueRangeRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub key_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub value_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub offset: u64,
    #[prost(uint32, tag = "6")]
    pub length: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CloseHiveRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchHiveRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub query: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LocateSearchHitRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub key_path: ::prost::alloc::string::String,
    #[prost(uint32, tag = "4")]
    pub key_cell_offset: u32,
    #[prost(uint32, optional, tag = "5")]
    pub value_cell_offset: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "6")]
    pub value_index: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListHivesResponse {
    #[prost(oneof = "list_hives_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<list_hives_response::Result>,
}
/// Nested message and enum types in `ListHivesResponse`.
pub mod list_hives_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::HivePage),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct OpenHiveResponse {
    #[prost(oneof = "open_hive_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<open_hive_response::Result>,
}
/// Nested message and enum types in `OpenHiveResponse`.
pub mod open_hive_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::HiveSession),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ResolveKeyResponse {
    #[prost(oneof = "resolve_key_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<resolve_key_response::Result>,
}
/// Nested message and enum types in `ResolveKeyResponse`.
pub mod resolve_key_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::KeyMetadata),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListSubkeysResponse {
    #[prost(oneof = "list_subkeys_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<list_subkeys_response::Result>,
}
/// Nested message and enum types in `ListSubkeysResponse`.
pub mod list_subkeys_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::KeyPage),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListValuesResponse {
    #[prost(oneof = "list_values_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<list_values_response::Result>,
}
/// Nested message and enum types in `ListValuesResponse`.
pub mod list_values_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ValuePage),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadValueRangeResponse {
    #[prost(oneof = "read_value_range_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<read_value_range_response::Result>,
}
/// Nested message and enum types in `ReadValueRangeResponse`.
pub mod read_value_range_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ValueRange),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CloseHiveResponse {
    #[prost(oneof = "close_hive_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<close_hive_response::Result>,
}
/// Nested message and enum types in `CloseHiveResponse`.
pub mod close_hive_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(bool, tag = "1")]
        Value(bool),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchHiveResponse {
    #[prost(oneof = "search_hive_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<search_hive_response::Result>,
}
/// Nested message and enum types in `SearchHiveResponse`.
pub mod search_hive_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::SearchPage),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LocateSearchHitResponse {
    #[prost(oneof = "locate_search_hit_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<locate_search_hit_response::Result>,
}
/// Nested message and enum types in `LocateSearchHitResponse`.
pub mod locate_search_hit_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::SearchLocation),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum HiveView {
    Unspecified = 0,
    Base = 1,
    Recovered = 2,
}
impl HiveView {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            HiveView::Unspecified => "HIVE_VIEW_UNSPECIFIED",
            HiveView::Base => "HIVE_VIEW_BASE",
            HiveView::Recovered => "HIVE_VIEW_RECOVERED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "HIVE_VIEW_UNSPECIFIED" => Some(Self::Unspecified),
            "HIVE_VIEW_BASE" => Some(Self::Base),
            "HIVE_VIEW_RECOVERED" => Some(Self::Recovered),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum HiveReadState {
    Unspecified = 0,
    Candidate = 1,
    Readable = 2,
    Locked = 3,
    Unsupported = 4,
    Corrupt = 5,
}
impl HiveReadState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            HiveReadState::Unspecified => "HIVE_READ_STATE_UNSPECIFIED",
            HiveReadState::Candidate => "HIVE_READ_STATE_CANDIDATE",
            HiveReadState::Readable => "HIVE_READ_STATE_READABLE",
            HiveReadState::Locked => "HIVE_READ_STATE_LOCKED",
            HiveReadState::Unsupported => "HIVE_READ_STATE_UNSUPPORTED",
            HiveReadState::Corrupt => "HIVE_READ_STATE_CORRUPT",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "HIVE_READ_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "HIVE_READ_STATE_CANDIDATE" => Some(Self::Candidate),
            "HIVE_READ_STATE_READABLE" => Some(Self::Readable),
            "HIVE_READ_STATE_LOCKED" => Some(Self::Locked),
            "HIVE_READ_STATE_UNSUPPORTED" => Some(Self::Unsupported),
            "HIVE_READ_STATE_CORRUPT" => Some(Self::Corrupt),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ItemReadState {
    Unspecified = 0,
    Readable = 1,
    Deferred = 2,
    Unsupported = 3,
    Corrupt = 4,
}
impl ItemReadState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ItemReadState::Unspecified => "ITEM_READ_STATE_UNSPECIFIED",
            ItemReadState::Readable => "ITEM_READ_STATE_READABLE",
            ItemReadState::Deferred => "ITEM_READ_STATE_DEFERRED",
            ItemReadState::Unsupported => "ITEM_READ_STATE_UNSUPPORTED",
            ItemReadState::Corrupt => "ITEM_READ_STATE_CORRUPT",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "ITEM_READ_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "ITEM_READ_STATE_READABLE" => Some(Self::Readable),
            "ITEM_READ_STATE_DEFERRED" => Some(Self::Deferred),
            "ITEM_READ_STATE_UNSUPPORTED" => Some(Self::Unsupported),
            "ITEM_READ_STATE_CORRUPT" => Some(Self::Corrupt),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum OverlaySource {
    Unspecified = 0,
    Base = 1,
    Recovered = 2,
    Merged = 3,
}
impl OverlaySource {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            OverlaySource::Unspecified => "OVERLAY_SOURCE_UNSPECIFIED",
            OverlaySource::Base => "OVERLAY_SOURCE_BASE",
            OverlaySource::Recovered => "OVERLAY_SOURCE_RECOVERED",
            OverlaySource::Merged => "OVERLAY_SOURCE_MERGED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "OVERLAY_SOURCE_UNSPECIFIED" => Some(Self::Unspecified),
            "OVERLAY_SOURCE_BASE" => Some(Self::Base),
            "OVERLAY_SOURCE_RECOVERED" => Some(Self::Recovered),
            "OVERLAY_SOURCE_MERGED" => Some(Self::Merged),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum CoverageStatus {
    Unspecified = 0,
    Complete = 1,
    Partial = 2,
}
impl CoverageStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            CoverageStatus::Unspecified => "COVERAGE_STATUS_UNSPECIFIED",
            CoverageStatus::Complete => "COVERAGE_STATUS_COMPLETE",
            CoverageStatus::Partial => "COVERAGE_STATUS_PARTIAL",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "COVERAGE_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "COVERAGE_STATUS_COMPLETE" => Some(Self::Complete),
            "COVERAGE_STATUS_PARTIAL" => Some(Self::Partial),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ValueDecodeStatus {
    Unspecified = 0,
    Decoded = 1,
    RawOnly = 2,
    Partial = 3,
}
impl ValueDecodeStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ValueDecodeStatus::Unspecified => "VALUE_DECODE_STATUS_UNSPECIFIED",
            ValueDecodeStatus::Decoded => "VALUE_DECODE_STATUS_DECODED",
            ValueDecodeStatus::RawOnly => "VALUE_DECODE_STATUS_RAW_ONLY",
            ValueDecodeStatus::Partial => "VALUE_DECODE_STATUS_PARTIAL",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "VALUE_DECODE_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "VALUE_DECODE_STATUS_DECODED" => Some(Self::Decoded),
            "VALUE_DECODE_STATUS_RAW_ONLY" => Some(Self::RawOnly),
            "VALUE_DECODE_STATUS_PARTIAL" => Some(Self::Partial),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum RecoveryStatus {
    Unspecified = 0,
    NotNeeded = 1,
    Recovered = 2,
    Partial = 3,
    Failed = 4,
}
impl RecoveryStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            RecoveryStatus::Unspecified => "RECOVERY_STATUS_UNSPECIFIED",
            RecoveryStatus::NotNeeded => "RECOVERY_STATUS_NOT_NEEDED",
            RecoveryStatus::Recovered => "RECOVERY_STATUS_RECOVERED",
            RecoveryStatus::Partial => "RECOVERY_STATUS_PARTIAL",
            RecoveryStatus::Failed => "RECOVERY_STATUS_FAILED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "RECOVERY_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "RECOVERY_STATUS_NOT_NEEDED" => Some(Self::NotNeeded),
            "RECOVERY_STATUS_RECOVERED" => Some(Self::Recovered),
            "RECOVERY_STATUS_PARTIAL" => Some(Self::Partial),
            "RECOVERY_STATUS_FAILED" => Some(Self::Failed),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum LogSlot {
    Unspecified = 0,
    Log1 = 1,
    Log2 = 2,
}
impl LogSlot {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            LogSlot::Unspecified => "LOG_SLOT_UNSPECIFIED",
            LogSlot::Log1 => "LOG_SLOT_LOG1",
            LogSlot::Log2 => "LOG_SLOT_LOG2",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "LOG_SLOT_UNSPECIFIED" => Some(Self::Unspecified),
            "LOG_SLOT_LOG1" => Some(Self::Log1),
            "LOG_SLOT_LOG2" => Some(Self::Log2),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum LogFormat {
    Unspecified = 0,
    Hvle = 1,
    Dirt = 2,
}
impl LogFormat {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            LogFormat::Unspecified => "LOG_FORMAT_UNSPECIFIED",
            LogFormat::Hvle => "LOG_FORMAT_HVLE",
            LogFormat::Dirt => "LOG_FORMAT_DIRT",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "LOG_FORMAT_UNSPECIFIED" => Some(Self::Unspecified),
            "LOG_FORMAT_HVLE" => Some(Self::Hvle),
            "LOG_FORMAT_DIRT" => Some(Self::Dirt),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum LogStatus {
    Unspecified = 0,
    Applied = 1,
    NotNeeded = 2,
    Stale = 3,
    Invalid = 4,
    Unavailable = 5,
    Duplicate = 6,
    NotSelected = 7,
    Missing = 8,
    Ambiguous = 9,
    Locked = 10,
    TooLarge = 11,
}
impl LogStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            LogStatus::Unspecified => "LOG_STATUS_UNSPECIFIED",
            LogStatus::Applied => "LOG_STATUS_APPLIED",
            LogStatus::NotNeeded => "LOG_STATUS_NOT_NEEDED",
            LogStatus::Stale => "LOG_STATUS_STALE",
            LogStatus::Invalid => "LOG_STATUS_INVALID",
            LogStatus::Unavailable => "LOG_STATUS_UNAVAILABLE",
            LogStatus::Duplicate => "LOG_STATUS_DUPLICATE",
            LogStatus::NotSelected => "LOG_STATUS_NOT_SELECTED",
            LogStatus::Missing => "LOG_STATUS_MISSING",
            LogStatus::Ambiguous => "LOG_STATUS_AMBIGUOUS",
            LogStatus::Locked => "LOG_STATUS_LOCKED",
            LogStatus::TooLarge => "LOG_STATUS_TOO_LARGE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "LOG_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "LOG_STATUS_APPLIED" => Some(Self::Applied),
            "LOG_STATUS_NOT_NEEDED" => Some(Self::NotNeeded),
            "LOG_STATUS_STALE" => Some(Self::Stale),
            "LOG_STATUS_INVALID" => Some(Self::Invalid),
            "LOG_STATUS_UNAVAILABLE" => Some(Self::Unavailable),
            "LOG_STATUS_DUPLICATE" => Some(Self::Duplicate),
            "LOG_STATUS_NOT_SELECTED" => Some(Self::NotSelected),
            "LOG_STATUS_MISSING" => Some(Self::Missing),
            "LOG_STATUS_AMBIGUOUS" => Some(Self::Ambiguous),
            "LOG_STATUS_LOCKED" => Some(Self::Locked),
            "LOG_STATUS_TOO_LARGE" => Some(Self::TooLarge),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
