// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NestedImportRequest {
    #[prost(message, optional, tag = "1")]
    pub file_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NestedLineage {
    #[prost(message, optional, tag = "1")]
    pub parent_file_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
    #[prost(string, tag = "2")]
    pub nested_file_path: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub derived_data_source_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, tag = "4")]
    pub offset: u64,
    #[prost(uint64, tag = "5")]
    pub length: u64,
    #[prost(string, tag = "6")]
    pub probe_kind: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NestedMaterialized {
    #[prost(message, optional, tag = "1")]
    pub lineage: ::core::option::Option<NestedLineage>,
    #[prost(string, tag = "2")]
    pub derived_data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub import_state: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "4")]
    pub import_job_id: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetNestedLineageRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub parent_source: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NestedLineages {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<NestedLineage>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetNestedLineageResponse {
    #[prost(oneof = "get_nested_lineage_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_nested_lineage_response::Result>,
}
/// Nested message and enum types in `GetNestedLineageResponse`.
pub mod get_nested_lineage_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::NestedLineages),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MaterializeNestedRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub file_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
}
// @@protoc_insertion_point(module)
