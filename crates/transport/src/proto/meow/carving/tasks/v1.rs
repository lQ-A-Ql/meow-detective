// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CarvingRequest {
    #[prost(message, optional, tag = "1")]
    pub source_revision: ::core::option::Option<super::super::super::common::v1::SourceRevisionRef>,
    #[prost(uint64, optional, tag = "2")]
    pub offset: ::core::option::Option<u64>,
    #[prost(uint64, optional, tag = "3")]
    pub length: ::core::option::Option<u64>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CarvedArtifact {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub source_revision: ::core::option::Option<super::super::super::common::v1::SourceRevisionRef>,
    #[prost(string, tag = "3")]
    pub input_fingerprint: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub view: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub offset: u64,
    #[prost(uint64, tag = "6")]
    pub length: u64,
    #[prost(bytes = "vec", tag = "7")]
    pub sha256: ::prost::alloc::vec::Vec<u8>,
    #[prost(string, tag = "8")]
    pub validator_version: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CarvingRejection {
    #[prost(uint64, tag = "1")]
    pub offset: u64,
    #[prost(string, tag = "2")]
    pub status: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub reason: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CarvingSummary {
    #[prost(uint64, tag = "1")]
    pub scanned_bytes: u64,
    #[prost(uint64, tag = "2")]
    pub range_offset: u64,
    #[prost(uint64, tag = "3")]
    pub range_length: u64,
    #[prost(uint32, tag = "4")]
    pub candidates: u32,
    #[prost(uint32, tag = "5")]
    pub complete: u32,
    #[prost(uint32, tag = "6")]
    pub partial: u32,
    #[prost(uint32, tag = "7")]
    pub rejected: u32,
    #[prost(message, repeated, tag = "8")]
    pub artifacts: ::prost::alloc::vec::Vec<CarvedArtifact>,
    #[prost(bool, tag = "9")]
    pub artifacts_truncated: bool,
    #[prost(message, repeated, tag = "10")]
    pub rejections: ::prost::alloc::vec::Vec<CarvingRejection>,
}
// @@protoc_insertion_point(module)
