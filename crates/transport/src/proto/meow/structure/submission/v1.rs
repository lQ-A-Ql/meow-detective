// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct IntakeReference {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub ticket_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub acquisition_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InputReference {
    #[prost(oneof = "input_reference::Input", tags = "1, 2")]
    pub input: ::core::option::Option<input_reference::Input>,
}
/// Nested message and enum types in `InputReference`.
pub mod input_reference {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Input {
        #[prost(message, tag = "1")]
        Registered(super::super::super::super::common::v1::SourceCaptureRef),
        #[prost(message, tag = "2")]
        Intake(super::IntakeReference),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ResourcePolicy {
    #[prost(uint64, tag = "1")]
    pub bytes: u64,
    #[prost(uint32, tag = "2")]
    pub readers: u32,
    #[prost(uint32, tag = "3")]
    pub handles: u32,
    #[prost(uint32, tag = "4")]
    pub cpu: u32,
    #[prost(uint32, tag = "5")]
    pub io_domains: u32,
    #[prost(enumeration = "super::super::primitives::v1::ReadPriority", tag = "6")]
    pub priority: i32,
    #[prost(uint64, optional, tag = "7")]
    pub deadline_unix_ms: ::core::option::Option<u64>,
    #[prost(uint32, tag = "8")]
    pub active_work_items: u32,
    #[prost(uint32, tag = "9")]
    pub page_rows: u32,
    #[prost(uint64, tag = "10")]
    pub page_bytes: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ImportSetMember {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "2")]
    pub index: u32,
    #[prost(uint32, tag = "3")]
    pub count: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceImportOptions {
    #[prost(string, tag = "1")]
    pub source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub source_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub platform: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "4")]
    pub profile: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "5")]
    pub import_set: ::core::option::Option<ImportSetMember>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ImportOptions {
    #[prost(message, repeated, tag = "1")]
    pub sources: ::prost::alloc::vec::Vec<SourceImportOptions>,
    #[prost(string, tag = "2")]
    pub analysis_mode: ::prost::alloc::string::String,
    #[prost(uint32, optional, tag = "3")]
    pub max_import_workers: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    pub max_analysis_workers: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StructureSubmission {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "2")]
    pub inputs: ::prost::alloc::vec::Vec<InputReference>,
    #[prost(message, repeated, tag = "3")]
    pub targets: ::prost::alloc::vec::Vec<super::super::selectors::v1::TargetSelector>,
    #[prost(message, optional, tag = "4")]
    pub version_selection: ::core::option::Option<super::super::primitives::v1::VersionSelection>,
    #[prost(
        enumeration = "super::super::primitives::v1::Goal",
        repeated,
        tag = "5"
    )]
    pub goals: ::prost::alloc::vec::Vec<i32>,
    #[prost(string, repeated, tag = "6")]
    pub analysis_profiles: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "7")]
    pub resource_policy: ::core::option::Option<ResourcePolicy>,
    #[prost(string, repeated, tag = "8")]
    pub adapter_hints: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "9")]
    pub import_options: ::core::option::Option<ImportOptions>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PlanRunRequest {
    #[prost(message, optional, tag = "1")]
    pub submission: ::core::option::Option<StructureSubmission>,
    #[prost(string, tag = "2")]
    pub client_request_key: ::prost::alloc::string::String,
}
// @@protoc_insertion_point(module)
