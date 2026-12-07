// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NamespacePage {
    #[prost(string, optional, tag = "1")]
    pub input_cursor: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, tag = "2")]
    pub first_ordinal: u64,
    #[prost(uint64, tag = "3")]
    pub object_count: u64,
    #[prost(string, tag = "4")]
    pub page_sha256: ::prost::alloc::string::String,
    #[prost(bool, tag = "5")]
    pub verified: bool,
    #[prost(oneof = "namespace_page::End", tags = "6, 7")]
    pub end: ::core::option::Option<namespace_page::End>,
}
/// Nested message and enum types in `NamespacePage`.
pub mod namespace_page {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum End {
        #[prost(string, tag = "6")]
        MoreCursor(::prost::alloc::string::String),
        #[prost(string, tag = "7")]
        EofWitnessSha256(::prost::alloc::string::String),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NamespaceManifest {
    #[prost(uint64, tag = "1")]
    pub page_count: u64,
    #[prost(uint64, tag = "2")]
    pub verified_objects: u64,
    #[prost(string, tag = "3")]
    pub last_page_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub last_receipt_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub eof_witness_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub manifest_sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NamespaceCoverage {
    #[prost(message, optional, tag = "1")]
    pub context: ::core::option::Option<super::super::context::v1::CoverageContext>,
    #[prost(string, tag = "2")]
    pub root_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub query_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub ordering_id: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "5")]
    pub pages: ::prost::alloc::vec::Vec<NamespacePage>,
    #[prost(message, optional, tag = "6")]
    pub manifest: ::core::option::Option<NamespaceManifest>,
}
// @@protoc_insertion_point(module)
