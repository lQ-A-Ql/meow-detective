// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CapabilityProgress {
    #[prost(uint64, tag = "1")]
    pub done: u64,
    #[prost(uint64, optional, tag = "2")]
    pub total: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "3")]
    pub phase: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CapabilityAttempt {
    #[prost(string, tag = "1")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(enumeration = "CapabilityState", tag = "3")]
    pub state: i32,
    #[prost(message, optional, tag = "4")]
    pub progress: ::core::option::Option<CapabilityProgress>,
    #[prost(string, optional, tag = "5")]
    pub detail: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceCapability {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(enumeration = "CapabilityKind", tag = "2")]
    pub capability: i32,
    #[prost(enumeration = "CapabilityState", tag = "3")]
    pub state: i32,
    #[prost(int64, tag = "4")]
    pub revision: i64,
    #[prost(message, optional, tag = "5")]
    pub progress: ::core::option::Option<CapabilityProgress>,
    #[prost(string, optional, tag = "6")]
    pub detail: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "7")]
    pub error_code: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, tag = "8")]
    pub derived: bool,
    #[prost(string, tag = "9")]
    pub updated_at: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "10")]
    pub active_attempt: ::core::option::Option<CapabilityAttempt>,
    #[prost(message, optional, tag = "11")]
    pub result_receipt: ::core::option::Option<super::super::evidence::v1::ReceiptRef>,
    #[prost(string, optional, tag = "12")]
    pub result_sha256: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CapabilityMatrix {
    #[prost(message, repeated, tag = "1")]
    pub sources: ::prost::alloc::vec::Vec<SourceCapability>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetSourceCapabilitiesRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceCapabilityRequest {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(enumeration = "CapabilityKind", tag = "2")]
    pub capability: i32,
    #[prost(string, tag = "3")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CapabilityMatrixResponse {
    #[prost(oneof = "capability_matrix_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<capability_matrix_response::Result>,
}
/// Nested message and enum types in `CapabilityMatrixResponse`.
pub mod capability_matrix_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::CapabilityMatrix),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CancelSourceCapabilityResult {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CancelSourceCapabilityResponse {
    #[prost(oneof = "cancel_source_capability_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<cancel_source_capability_response::Result>,
}
/// Nested message and enum types in `CancelSourceCapabilityResponse`.
pub mod cancel_source_capability_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::CancelSourceCapabilityResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum CapabilityKind {
    Unspecified = 0,
    Catalog = 1,
    Search = 2,
    Timeline = 3,
    Graph = 4,
    PlatformFacts = 5,
    Artifacts = 6,
}
impl CapabilityKind {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            CapabilityKind::Unspecified => "CAPABILITY_KIND_UNSPECIFIED",
            CapabilityKind::Catalog => "CAPABILITY_KIND_CATALOG",
            CapabilityKind::Search => "CAPABILITY_KIND_SEARCH",
            CapabilityKind::Timeline => "CAPABILITY_KIND_TIMELINE",
            CapabilityKind::Graph => "CAPABILITY_KIND_GRAPH",
            CapabilityKind::PlatformFacts => "CAPABILITY_KIND_PLATFORM_FACTS",
            CapabilityKind::Artifacts => "CAPABILITY_KIND_ARTIFACTS",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "CAPABILITY_KIND_UNSPECIFIED" => Some(Self::Unspecified),
            "CAPABILITY_KIND_CATALOG" => Some(Self::Catalog),
            "CAPABILITY_KIND_SEARCH" => Some(Self::Search),
            "CAPABILITY_KIND_TIMELINE" => Some(Self::Timeline),
            "CAPABILITY_KIND_GRAPH" => Some(Self::Graph),
            "CAPABILITY_KIND_PLATFORM_FACTS" => Some(Self::PlatformFacts),
            "CAPABILITY_KIND_ARTIFACTS" => Some(Self::Artifacts),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum CapabilityState {
    Unspecified = 0,
    Pending = 1,
    Queued = 2,
    Running = 3,
    Ready = 4,
    Partial = 5,
    Deferred = 6,
    Failed = 7,
    Stale = 8,
    Cancelled = 9,
    NotApplicable = 10,
}
impl CapabilityState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            CapabilityState::Unspecified => "CAPABILITY_STATE_UNSPECIFIED",
            CapabilityState::Pending => "CAPABILITY_STATE_PENDING",
            CapabilityState::Queued => "CAPABILITY_STATE_QUEUED",
            CapabilityState::Running => "CAPABILITY_STATE_RUNNING",
            CapabilityState::Ready => "CAPABILITY_STATE_READY",
            CapabilityState::Partial => "CAPABILITY_STATE_PARTIAL",
            CapabilityState::Deferred => "CAPABILITY_STATE_DEFERRED",
            CapabilityState::Failed => "CAPABILITY_STATE_FAILED",
            CapabilityState::Stale => "CAPABILITY_STATE_STALE",
            CapabilityState::Cancelled => "CAPABILITY_STATE_CANCELLED",
            CapabilityState::NotApplicable => "CAPABILITY_STATE_NOT_APPLICABLE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "CAPABILITY_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "CAPABILITY_STATE_PENDING" => Some(Self::Pending),
            "CAPABILITY_STATE_QUEUED" => Some(Self::Queued),
            "CAPABILITY_STATE_RUNNING" => Some(Self::Running),
            "CAPABILITY_STATE_READY" => Some(Self::Ready),
            "CAPABILITY_STATE_PARTIAL" => Some(Self::Partial),
            "CAPABILITY_STATE_DEFERRED" => Some(Self::Deferred),
            "CAPABILITY_STATE_FAILED" => Some(Self::Failed),
            "CAPABILITY_STATE_STALE" => Some(Self::Stale),
            "CAPABILITY_STATE_CANCELLED" => Some(Self::Cancelled),
            "CAPABILITY_STATE_NOT_APPLICABLE" => Some(Self::NotApplicable),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
