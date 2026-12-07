// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceProjectionStatus {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(enumeration = "ProjectionState", tag = "2")]
    pub state: i32,
    #[prost(string, optional, tag = "3")]
    pub identity: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, tag = "4")]
    pub inserted_events: u64,
    #[prost(uint64, optional, tag = "5")]
    pub required_bytes: ::core::option::Option<u64>,
    #[prost(uint64, optional, tag = "6")]
    pub available_bytes: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "7")]
    pub reason: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub updated_at: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TimelineProjectionStatus {
    #[prost(enumeration = "ProjectionState", tag = "1")]
    pub state: i32,
    #[prost(message, repeated, tag = "2")]
    pub sources: ::prost::alloc::vec::Vec<SourceProjectionStatus>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetTimelineProjectionStatusRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RebuildTimelineProjectionRequest {
    #[prost(string, optional, tag = "1")]
    pub data_source_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "2")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetTimelineProjectionStatusResponse {
    #[prost(
        oneof = "get_timeline_projection_status_response::Result",
        tags = "1, 2"
    )]
    pub result: ::core::option::Option<get_timeline_projection_status_response::Result>,
}
/// Nested message and enum types in `GetTimelineProjectionStatusResponse`.
pub mod get_timeline_projection_status_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::TimelineProjectionStatus),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RebuildTimelineProjectionResponse {
    #[prost(oneof = "rebuild_timeline_projection_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<rebuild_timeline_projection_response::Result>,
}
/// Nested message and enum types in `RebuildTimelineProjectionResponse`.
pub mod rebuild_timeline_projection_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::TimelineProjectionStatus),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ProjectionState {
    Unspecified = 0,
    Complete = 1,
    Building = 2,
    Deferred = 3,
}
impl ProjectionState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ProjectionState::Unspecified => "PROJECTION_STATE_UNSPECIFIED",
            ProjectionState::Complete => "PROJECTION_STATE_COMPLETE",
            ProjectionState::Building => "PROJECTION_STATE_BUILDING",
            ProjectionState::Deferred => "PROJECTION_STATE_DEFERRED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "PROJECTION_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "PROJECTION_STATE_COMPLETE" => Some(Self::Complete),
            "PROJECTION_STATE_BUILDING" => Some(Self::Building),
            "PROJECTION_STATE_DEFERRED" => Some(Self::Deferred),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
