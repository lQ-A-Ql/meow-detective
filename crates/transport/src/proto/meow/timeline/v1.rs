// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TimelineEvent {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub data_source_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "3")]
    pub source_object_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub event_type: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub ts: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub title: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub description: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "8")]
    pub parser_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub parser_version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(float, optional, tag = "10")]
    pub confidence: ::core::option::Option<f32>,
    #[prost(string, optional, tag = "11")]
    pub source_attribution: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(map = "string, message", tag = "12")]
    pub attrs: ::std::collections::HashMap<
        ::prost::alloc::string::String,
        super::super::common::v1::AttributeValue,
    >,
    #[prost(message, optional, tag = "13")]
    pub evidence_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
    #[prost(message, optional, tag = "14")]
    pub origin: ::core::option::Option<super::super::common::v1::ResultOrigin>,
    #[prost(message, optional, tag = "15")]
    pub source_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TimelinePage {
    #[prost(uint64, tag = "1")]
    pub total: u64,
    #[prost(message, repeated, tag = "2")]
    pub items: ::prost::alloc::vec::Vec<TimelineEvent>,
    #[prost(string, optional, tag = "3")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetTimelineEventsRequest {
    #[prost(uint64, tag = "1")]
    pub offset: u64,
    #[prost(uint32, optional, tag = "2")]
    pub limit: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "3")]
    pub time_start: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub time_end: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub event_type: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "7")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetTimelineEventByIdRequest {
    #[prost(message, optional, tag = "2")]
    pub event_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetTimelineEventsResponse {
    #[prost(oneof = "get_timeline_events_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_timeline_events_response::Result>,
}
/// Nested message and enum types in `GetTimelineEventsResponse`.
pub mod get_timeline_events_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::TimelinePage),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetTimelineEventByIdResponse {
    #[prost(oneof = "get_timeline_event_by_id_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_timeline_event_by_id_response::Result>,
}
/// Nested message and enum types in `GetTimelineEventByIdResponse`.
pub mod get_timeline_event_by_id_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::TimelineEvent),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
