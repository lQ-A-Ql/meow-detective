// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CitationTarget {
    #[prost(oneof = "citation_target::Value", tags = "1, 2, 3, 4")]
    pub value: ::core::option::Option<citation_target::Value>,
}
/// Nested message and enum types in `CitationTarget`.
pub mod citation_target {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Value {
        #[prost(message, tag = "1")]
        Evidence(super::super::super::super::evidence::v1::EvidenceRef),
        #[prost(string, tag = "2")]
        EntityId(::prost::alloc::string::String),
        #[prost(string, tag = "3")]
        LeadId(::prost::alloc::string::String),
        #[prost(string, tag = "4")]
        NotebookEntryId(::prost::alloc::string::String),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AddCitationRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub entry_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub target: ::core::option::Option<CitationTarget>,
    #[prost(string, tag = "4")]
    pub display_label: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub snippet: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Citation {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub entry_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub target: ::core::option::Option<CitationTarget>,
    #[prost(string, tag = "4")]
    pub display_label: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub snippet: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub cited_at: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CitationResponse {
    #[prost(oneof = "citation_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<citation_response::Result>,
}
/// Nested message and enum types in `CitationResponse`.
pub mod citation_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::Citation),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
