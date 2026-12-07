// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ArtifactRow {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub artifact_type: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub title: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub summary: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub source_object_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub extractor_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "7")]
    pub extractor_version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(float, optional, tag = "8")]
    pub confidence: ::core::option::Option<f32>,
    #[prost(string, optional, tag = "9")]
    pub source_attribution: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "10")]
    pub created_at: ::prost::alloc::string::String,
    #[prost(map = "string, message", tag = "11")]
    pub attrs: ::std::collections::HashMap<
        ::prost::alloc::string::String,
        super::super::common::v1::AttributeValue,
    >,
    #[prost(message, optional, tag = "12")]
    pub evidence_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
    #[prost(message, optional, tag = "13")]
    pub origin: ::core::option::Option<super::super::common::v1::ResultOrigin>,
    #[prost(message, optional, tag = "14")]
    pub source_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FamilyCount {
    #[prost(string, tag = "1")]
    pub family: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub count: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ArtifactFamilies {
    #[prost(string, repeated, tag = "1")]
    pub families: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ArtifactFamilyCounts {
    #[prost(message, repeated, tag = "1")]
    pub counts: ::prost::alloc::vec::Vec<FamilyCount>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ArtifactPage {
    #[prost(uint64, tag = "1")]
    pub total: u64,
    #[prost(message, repeated, tag = "2")]
    pub items: ::prost::alloc::vec::Vec<ArtifactRow>,
    #[prost(string, optional, tag = "3")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetArtifactFamiliesRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetArtifactRowsRequest {
    #[prost(string, optional, tag = "1")]
    pub family: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, tag = "2")]
    pub offset: u64,
    #[prost(uint32, optional, tag = "3")]
    pub limit: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "4")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetArtifactByIdRequest {
    #[prost(message, optional, tag = "2")]
    pub artifact_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetArtifactFamilyCountsRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetArtifactFamiliesResponse {
    #[prost(oneof = "get_artifact_families_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_artifact_families_response::Result>,
}
/// Nested message and enum types in `GetArtifactFamiliesResponse`.
pub mod get_artifact_families_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ArtifactFamilies),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetArtifactRowsResponse {
    #[prost(oneof = "get_artifact_rows_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_artifact_rows_response::Result>,
}
/// Nested message and enum types in `GetArtifactRowsResponse`.
pub mod get_artifact_rows_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ArtifactPage),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetArtifactByIdResponse {
    #[prost(oneof = "get_artifact_by_id_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_artifact_by_id_response::Result>,
}
/// Nested message and enum types in `GetArtifactByIdResponse`.
pub mod get_artifact_by_id_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ArtifactRow),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetArtifactFamilyCountsResponse {
    #[prost(oneof = "get_artifact_family_counts_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_artifact_family_counts_response::Result>,
}
/// Nested message and enum types in `GetArtifactFamilyCountsResponse`.
pub mod get_artifact_family_counts_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ArtifactFamilyCounts),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
