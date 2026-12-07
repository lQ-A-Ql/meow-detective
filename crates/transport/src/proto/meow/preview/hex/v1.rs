// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StartSearchRequest {
    #[prost(message, optional, tag = "1")]
    pub file_ref: ::core::option::Option<super::super::super::evidence::v1::EvidenceRef>,
    #[prost(enumeration = "SearchMode", tag = "2")]
    pub mode: i32,
    #[prost(string, tag = "3")]
    pub pattern: ::prost::alloc::string::String,
    #[prost(uint32, optional, tag = "4")]
    pub max_matches: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchFileRequest {
    #[prost(message, optional, tag = "1")]
    pub file_ref: ::core::option::Option<super::super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchStatus {
    #[prost(string, tag = "1")]
    pub task_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(enumeration = "SearchPhase", tag = "3")]
    pub phase: i32,
    #[prost(uint64, tag = "4")]
    pub scanned_bytes: u64,
    #[prost(uint64, tag = "5")]
    pub total_bytes: u64,
    #[prost(uint64, repeated, tag = "6")]
    pub matches: ::prost::alloc::vec::Vec<u64>,
    #[prost(bool, tag = "7")]
    pub truncated: bool,
    #[prost(string, optional, tag = "8")]
    pub error: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "9")]
    pub file_ref: ::core::option::Option<super::super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StartSearchResponse {
    #[prost(oneof = "start_search_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<start_search_response::Result>,
}
/// Nested message and enum types in `StartSearchResponse`.
pub mod start_search_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::SearchStatus),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchStatusResult {
    #[prost(message, optional, tag = "1")]
    pub status: ::core::option::Option<SearchStatus>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchStatusResponse {
    #[prost(oneof = "search_status_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<search_status_response::Result>,
}
/// Nested message and enum types in `SearchStatusResponse`.
pub mod search_status_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::SearchStatusResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CancelSearchResult {
    #[prost(bool, tag = "1")]
    pub cancelled: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CancelSearchResponse {
    #[prost(oneof = "cancel_search_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<cancel_search_response::Result>,
}
/// Nested message and enum types in `CancelSearchResponse`.
pub mod cancel_search_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::CancelSearchResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum SearchMode {
    Unspecified = 0,
    Hex = 1,
    Ascii = 2,
}
impl SearchMode {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            SearchMode::Unspecified => "SEARCH_MODE_UNSPECIFIED",
            SearchMode::Hex => "SEARCH_MODE_HEX",
            SearchMode::Ascii => "SEARCH_MODE_ASCII",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "SEARCH_MODE_UNSPECIFIED" => Some(Self::Unspecified),
            "SEARCH_MODE_HEX" => Some(Self::Hex),
            "SEARCH_MODE_ASCII" => Some(Self::Ascii),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum SearchPhase {
    Unspecified = 0,
    Queued = 1,
    Running = 2,
    Cancelling = 3,
    Completed = 4,
    Cancelled = 5,
    Failed = 6,
}
impl SearchPhase {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            SearchPhase::Unspecified => "SEARCH_PHASE_UNSPECIFIED",
            SearchPhase::Queued => "SEARCH_PHASE_QUEUED",
            SearchPhase::Running => "SEARCH_PHASE_RUNNING",
            SearchPhase::Cancelling => "SEARCH_PHASE_CANCELLING",
            SearchPhase::Completed => "SEARCH_PHASE_COMPLETED",
            SearchPhase::Cancelled => "SEARCH_PHASE_CANCELLED",
            SearchPhase::Failed => "SEARCH_PHASE_FAILED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "SEARCH_PHASE_UNSPECIFIED" => Some(Self::Unspecified),
            "SEARCH_PHASE_QUEUED" => Some(Self::Queued),
            "SEARCH_PHASE_RUNNING" => Some(Self::Running),
            "SEARCH_PHASE_CANCELLING" => Some(Self::Cancelling),
            "SEARCH_PHASE_COMPLETED" => Some(Self::Completed),
            "SEARCH_PHASE_CANCELLED" => Some(Self::Cancelled),
            "SEARCH_PHASE_FAILED" => Some(Self::Failed),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
