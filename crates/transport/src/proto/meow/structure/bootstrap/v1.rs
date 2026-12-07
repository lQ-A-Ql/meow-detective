// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LogicalIdentity {
    #[prost(uint64, tag = "1")]
    pub logical_size: u64,
    #[prost(string, tag = "2")]
    pub logical_sha256: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "3")]
    pub verified_ranges: ::prost::alloc::vec::Vec<super::super::primitives::v1::ByteRange>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PhysicalMember {
    #[prost(uint32, tag = "1")]
    pub member_index: u32,
    #[prost(uint64, tag = "2")]
    pub byte_length: u64,
    #[prost(string, tag = "3")]
    pub sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PhysicalIdentity {
    #[prost(string, tag = "1")]
    pub metadata_identity: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub content_manifest_sha256: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "3")]
    pub members: ::prost::alloc::vec::Vec<PhysicalMember>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FrozenReceipt {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub definition: ::core::option::Option<super::super::planning::v1::BootstrapDefinition>,
    #[prost(message, optional, tag = "3")]
    pub capture: ::core::option::Option<super::super::super::common::v1::SourceCaptureRef>,
    #[prost(string, tag = "4")]
    pub owner_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "5")]
    pub logical: ::core::option::Option<LogicalIdentity>,
    #[prost(message, optional, tag = "6")]
    pub physical: ::core::option::Option<PhysicalIdentity>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceRevisionContent {
    #[prost(string, tag = "1")]
    pub acquisition_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub logical_size: u64,
    #[prost(string, optional, tag = "3")]
    pub metadata_identity: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "4")]
    pub metadata_identity_status: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub logical_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub logical_sha256_status: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "7")]
    pub container_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "8")]
    pub container_sha256_status: ::prost::alloc::string::String,
    #[prost(string, tag = "9")]
    pub consistency: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ObservationReceipt {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub definition: ::core::option::Option<super::super::planning::v1::BootstrapDefinition>,
    #[prost(message, optional, tag = "3")]
    pub capture: ::core::option::Option<super::super::super::common::v1::SourceCaptureRef>,
    #[prost(string, tag = "4")]
    pub owner_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "5")]
    pub content: ::core::option::Option<SourceRevisionContent>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BootstrapFailure {
    #[prost(message, optional, tag = "1")]
    pub definition: ::core::option::Option<super::super::planning::v1::BootstrapDefinition>,
    #[prost(message, optional, tag = "2")]
    pub failure: ::core::option::Option<super::super::failure::v1::TargetFailure>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BootstrapResult {
    #[prost(oneof = "bootstrap_result::Result", tags = "1, 2, 3")]
    pub result: ::core::option::Option<bootstrap_result::Result>,
}
/// Nested message and enum types in `BootstrapResult`.
pub mod bootstrap_result {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Frozen(super::FrozenReceipt),
        #[prost(message, tag = "2")]
        Observed(super::ObservationReceipt),
        #[prost(message, tag = "3")]
        Failed(super::BootstrapFailure),
    }
}
// @@protoc_insertion_point(module)
