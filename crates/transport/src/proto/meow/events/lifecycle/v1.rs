// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CaseOpened {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub case_name: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CaseClosed {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct JobMessage {
    #[prost(string, tag = "1")]
    pub job_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub detail: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct JobProgress {
    #[prost(string, tag = "1")]
    pub job_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "2")]
    pub progress: u32,
    #[prost(string, tag = "3")]
    pub detail: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceImported {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub job_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ArtifactAdded {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub artifact_type: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceProjection {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchIndexProgress {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub indexed_count: u64,
    #[prost(uint64, optional, tag = "4")]
    pub total_count: ::core::option::Option<u64>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PartitionProgress {
    #[prost(string, tag = "1")]
    pub job_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub current_partition: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub completed_partitions: u32,
    #[prost(uint32, tag = "4")]
    pub total_partitions: u32,
    #[prost(uint32, tag = "5")]
    pub partition_progress: u32,
    #[prost(string, tag = "6")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CapabilityStatusChanged {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(
        enumeration = "super::super::super::capability::v1::CapabilityKind",
        tag = "3"
    )]
    pub capability: i32,
    #[prost(
        enumeration = "super::super::super::capability::v1::CapabilityState",
        tag = "4"
    )]
    pub state: i32,
    #[prost(uint64, tag = "5")]
    pub revision: u64,
    #[prost(string, tag = "6")]
    pub attempt_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CapabilityProgress {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(
        enumeration = "super::super::super::capability::v1::CapabilityKind",
        tag = "3"
    )]
    pub capability: i32,
    #[prost(string, tag = "4")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub done: u64,
    #[prost(uint64, optional, tag = "6")]
    pub total: ::core::option::Option<u64>,
    #[prost(string, tag = "7")]
    pub phase: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StructureRunActivity {
    #[prost(string, tag = "1")]
    pub work_key: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub subject_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub target_id: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StructureRunTarget {
    #[prost(string, tag = "1")]
    pub target_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StructureRunRoot {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StructureRunChanged {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "4")]
    pub attempt_number: u32,
    #[prost(uint64, tag = "5")]
    pub sequence: u64,
    #[prost(oneof = "structure_run_changed::Scope", tags = "6, 7, 8")]
    pub scope: ::core::option::Option<structure_run_changed::Scope>,
}
/// Nested message and enum types in `StructureRunChanged`.
pub mod structure_run_changed {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Scope {
        #[prost(message, tag = "6")]
        Run(super::StructureRunRoot),
        #[prost(message, tag = "7")]
        Activity(super::StructureRunActivity),
        #[prost(message, tag = "8")]
        Target(super::StructureRunTarget),
    }
}
// @@protoc_insertion_point(module)
