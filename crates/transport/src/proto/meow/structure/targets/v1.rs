// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TargetResult {
    #[prost(string, tag = "1")]
    pub target_id: ::prost::alloc::string::String,
    #[prost(enumeration = "super::super::v1::TargetStatus", tag = "2")]
    pub status: i32,
    #[prost(
        enumeration = "super::super::primitives::v1::CapabilityKind",
        repeated,
        tag = "3"
    )]
    pub required_capabilities: ::prost::alloc::vec::Vec<i32>,
    #[prost(message, optional, tag = "4")]
    pub coverage: ::core::option::Option<super::super::coverage::v1::TargetCoverage>,
    #[prost(string, repeated, tag = "5")]
    pub evidence_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "6")]
    pub error: ::core::option::Option<super::super::failure::v1::TargetFailure>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StructureTarget {
    #[prost(message, optional, tag = "1")]
    pub result: ::core::option::Option<TargetResult>,
    #[prost(message, repeated, tag = "2")]
    pub lineage_subjects: ::prost::alloc::vec::Vec<super::super::super::evidence::v1::EvidenceRef>,
    #[prost(message, repeated, tag = "3")]
    pub source_lineage_subjects:
        ::prost::alloc::vec::Vec<super::super::super::evidence::v1::EvidenceRef>,
    #[prost(bool, tag = "4")]
    pub complete: bool,
    #[prost(bool, tag = "5")]
    pub has_proven_portion: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TargetPage {
    #[prost(message, optional, tag = "1")]
    pub snapshot: ::core::option::Option<super::super::query::v1::PageSnapshot>,
    #[prost(message, repeated, tag = "2")]
    pub entries: ::prost::alloc::vec::Vec<StructureTarget>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TargetPageResponse {
    #[prost(oneof = "target_page_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<target_page_response::Result>,
}
/// Nested message and enum types in `TargetPageResponse`.
pub mod target_page_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::TargetPage),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
