// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunPlan {
    #[prost(string, tag = "1")]
    pub request_sha256: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub submission: ::core::option::Option<super::super::submission::v1::StructureSubmission>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunSummary {
    #[prost(message, optional, tag = "1")]
    pub reference: ::core::option::Option<super::super::v1::RunReference>,
    #[prost(uint32, tag = "2")]
    pub attempt_number: u32,
    #[prost(uint64, tag = "3")]
    pub event_sequence: u64,
    #[prost(string, tag = "4")]
    pub query_version: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub target_count: u64,
    #[prost(uint64, tag = "6")]
    pub activity_count: u64,
    #[prost(message, optional, tag = "7")]
    pub plan: ::core::option::Option<RunPlan>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunSummaryResponse {
    #[prost(oneof = "run_summary_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<run_summary_response::Result>,
}
/// Nested message and enum types in `RunSummaryResponse`.
pub mod run_summary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::RunSummary),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunPageRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, tag = "4")]
    pub limit: u32,
    #[prost(uint32, tag = "5")]
    pub page_bytes: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PageSnapshot {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub query_version: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub event_sequence: u64,
    #[prost(string, optional, tag = "6")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
// @@protoc_insertion_point(module)
