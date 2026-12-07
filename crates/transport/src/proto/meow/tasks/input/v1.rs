// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceTaskInput {
    #[prost(message, optional, tag = "1")]
    pub binding: ::core::option::Option<super::super::super::evidence::v1::EvidenceBinding>,
    #[prost(string, tag = "2")]
    pub input_fingerprint: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistrySessionInput {
    #[prost(message, optional, tag = "1")]
    pub binding: ::core::option::Option<super::super::super::evidence::v1::EvidenceBinding>,
    #[prost(message, optional, tag = "2")]
    pub file_ref: ::core::option::Option<super::super::super::evidence::v1::EvidenceRef>,
    #[prost(string, tag = "3")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub source_fingerprint: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TaskInputIdentity {
    #[prost(oneof = "task_input_identity::Identity", tags = "1, 2")]
    pub identity: ::core::option::Option<task_input_identity::Identity>,
}
/// Nested message and enum types in `TaskInputIdentity`.
pub mod task_input_identity {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Identity {
        #[prost(message, tag = "1")]
        Source(super::SourceTaskInput),
        #[prost(message, tag = "2")]
        RegistrySession(super::RegistrySessionInput),
    }
}
// @@protoc_insertion_point(module)
