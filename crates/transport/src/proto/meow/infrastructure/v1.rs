// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InfrastructureEvidence {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub evidence_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
    #[prost(string, optional, tag = "3")]
    pub source_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "4")]
    pub line_number: ::core::option::Option<u64>,
    #[prost(string, tag = "5")]
    pub parser: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub assertion_kind: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InfrastructureGraphNode {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub domain: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub status: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub confidence: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "8")]
    pub source_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "9")]
    pub evidence: ::prost::alloc::vec::Vec<InfrastructureEvidence>,
    #[prost(string, optional, tag = "10")]
    pub version: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InfrastructureGraphEdge {
    #[prost(string, tag = "1")]
    pub source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub target_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub relation_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub confidence: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "6")]
    pub evidence: ::prost::alloc::vec::Vec<InfrastructureEvidence>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InfrastructureNetworkFact {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub environment_object_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "5")]
    pub evidence_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
    #[prost(string, tag = "6")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(uint64, tag = "7")]
    pub line_number: u64,
    #[prost(string, tag = "8")]
    pub fact_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "9")]
    pub subject: ::prost::alloc::string::String,
    #[prost(string, tag = "10")]
    pub value: ::prost::alloc::string::String,
    #[prost(string, tag = "11")]
    pub assertion_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "12")]
    pub confidence: ::prost::alloc::string::String,
    #[prost(string, tag = "13")]
    pub parser: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InfrastructureGraph {
    #[prost(message, repeated, tag = "1")]
    pub nodes: ::prost::alloc::vec::Vec<InfrastructureGraphNode>,
    #[prost(message, repeated, tag = "2")]
    pub edges: ::prost::alloc::vec::Vec<InfrastructureGraphEdge>,
    #[prost(message, repeated, tag = "3")]
    pub network_facts: ::prost::alloc::vec::Vec<InfrastructureNetworkFact>,
    #[prost(string, repeated, tag = "4")]
    pub network_diagnostics: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetInfrastructureGraphRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetInfrastructureGraphResponse {
    #[prost(oneof = "get_infrastructure_graph_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_infrastructure_graph_response::Result>,
}
/// Nested message and enum types in `GetInfrastructureGraphResponse`.
pub mod get_infrastructure_graph_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::InfrastructureGraph),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetStorageRangePlanRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub source_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub start: u64,
    #[prost(uint64, tag = "4")]
    pub length: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StorageRangePlan {
    #[prost(message, optional, tag = "4")]
    pub source: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
    #[prost(message, optional, tag = "5")]
    pub plan: ::core::option::Option<super::super::structure::operations::v1::ReadOperationPlan>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetStorageRangePlanResponse {
    #[prost(oneof = "get_storage_range_plan_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_storage_range_plan_response::Result>,
}
/// Nested message and enum types in `GetStorageRangePlanResponse`.
pub mod get_storage_range_plan_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::StorageRangePlan),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
