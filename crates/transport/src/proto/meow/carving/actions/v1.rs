// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CarvedArtifactPage {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<super::super::tasks::v1::CarvedArtifact>,
    #[prost(string, optional, tag = "2")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadCarvedArtifactRangeRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(uint32, tag = "4")]
    pub length: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CarvedRange {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub offset: u64,
    #[prost(bytes = "vec", tag = "3")]
    pub bytes: ::prost::alloc::vec::Vec<u8>,
    #[prost(bool, tag = "4")]
    pub eof: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExportCarvedArtifactRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub destination_path: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CarvedExport {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub bytes_written: u64,
    #[prost(string, tag = "3")]
    pub sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchCarvedArtifactsRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub query: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "4")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadCarvedArtifactRangeResponse {
    #[prost(oneof = "read_carved_artifact_range_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<read_carved_artifact_range_response::Result>,
}
/// Nested message and enum types in `ReadCarvedArtifactRangeResponse`.
pub mod read_carved_artifact_range_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::CarvedRange),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExportCarvedArtifactResponse {
    #[prost(oneof = "export_carved_artifact_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<export_carved_artifact_response::Result>,
}
/// Nested message and enum types in `ExportCarvedArtifactResponse`.
pub mod export_carved_artifact_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::CarvedExport),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchCarvedArtifactsResponse {
    #[prost(oneof = "search_carved_artifacts_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<search_carved_artifacts_response::Result>,
}
/// Nested message and enum types in `SearchCarvedArtifactsResponse`.
pub mod search_carved_artifacts_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::CarvedArtifactPage),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
