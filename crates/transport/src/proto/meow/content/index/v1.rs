// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ContentIndexRequest {
    #[prost(message, optional, tag = "1")]
    pub source_revision: ::core::option::Option<super::super::super::common::v1::SourceRevisionRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ContentIndexSummary {
    #[prost(uint64, tag = "1")]
    pub indexed: u64,
    #[prost(uint64, tag = "2")]
    pub binary: u64,
    #[prost(uint64, tag = "3")]
    pub oversized: u64,
    #[prost(uint64, tag = "4")]
    pub unreadable: u64,
    #[prost(uint64, tag = "5")]
    pub unsupported_encoding: u64,
    #[prost(uint64, tag = "6")]
    pub not_applicable: u64,
    #[prost(uint64, tag = "7")]
    pub expected: u64,
    #[prost(bool, tag = "8")]
    pub complete: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ContentIndexCoverage {
    #[prost(message, optional, tag = "1")]
    pub binding: ::core::option::Option<super::super::super::evidence::v1::EvidenceBinding>,
    #[prost(message, optional, tag = "2")]
    pub summary: ::core::option::Option<ContentIndexSummary>,
    #[prost(bool, tag = "3")]
    pub stale: bool,
    #[prost(string, optional, tag = "4")]
    pub input_fingerprint: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ContentIndexCoverageRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub source_revision: ::core::option::Option<super::super::super::common::v1::SourceRevisionRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ContentIndexCoverageResponse {
    #[prost(oneof = "content_index_coverage_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<content_index_coverage_response::Result>,
}
/// Nested message and enum types in `ContentIndexCoverageResponse`.
pub mod content_index_coverage_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ContentIndexCoverage),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
