// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceTaskRequest {
    #[prost(oneof = "evidence_task_request::Task", tags = "1, 2, 3, 4, 5, 6")]
    pub task: ::core::option::Option<evidence_task_request::Task>,
}
/// Nested message and enum types in `EvidenceTaskRequest`.
pub mod evidence_task_request {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Task {
        #[prost(message, tag = "1")]
        CarvePng(super::super::super::super::carving::tasks::v1::CarvingRequest),
        #[prost(message, tag = "2")]
        CarveZip(super::super::super::super::carving::tasks::v1::CarvingRequest),
        #[prost(message, tag = "3")]
        Digest(super::super::super::super::digest::v1::DigestRequest),
        #[prost(message, tag = "4")]
        NestedImport(super::super::super::super::nested::v1::NestedImportRequest),
        #[prost(message, tag = "5")]
        ContentIndex(super::super::super::super::content::index::v1::ContentIndexRequest),
        #[prost(message, tag = "6")]
        RegistrySearch(super::super::super::super::registry::search::v1::RegistrySearchRequest),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StartEvidenceTaskRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub request: ::core::option::Option<EvidenceTaskRequest>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceTaskRequestById {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub task_id: ::prost::alloc::string::String,
}
// @@protoc_insertion_point(module)
