// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FacetCount {
    #[prost(string, tag = "1")]
    pub value: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub count: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HistogramBucket {
    #[prost(string, tag = "1")]
    pub start_ts: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub end_ts: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub count: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TimelineFacets {
    #[prost(uint64, tag = "1")]
    pub total_events: u64,
    #[prost(string, optional, tag = "2")]
    pub start_ts: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub end_ts: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "4")]
    pub event_types: ::prost::alloc::vec::Vec<FacetCount>,
    #[prost(message, repeated, tag = "5")]
    pub data_sources: ::prost::alloc::vec::Vec<FacetCount>,
    #[prost(message, repeated, tag = "6")]
    pub histogram: ::prost::alloc::vec::Vec<HistogramBucket>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetTimelineFacetsRequest {
    #[prost(string, optional, tag = "1")]
    pub time_start: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub time_end: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub event_type: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "4")]
    pub bucket_count: ::core::option::Option<u32>,
    #[prost(string, tag = "5")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetTimelineFacetsResponse {
    #[prost(oneof = "get_timeline_facets_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_timeline_facets_response::Result>,
}
/// Nested message and enum types in `GetTimelineFacetsResponse`.
pub mod get_timeline_facets_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::TimelineFacets),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
