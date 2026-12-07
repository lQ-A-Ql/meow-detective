// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MissingCapabilities {
    #[prost(
        enumeration = "super::super::primitives::v1::CapabilityKind",
        repeated,
        tag = "1"
    )]
    pub capabilities: ::prost::alloc::vec::Vec<i32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ResourceLimit {
    #[prost(string, tag = "1")]
    pub resource: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub required: u64,
    #[prost(uint64, tag = "3")]
    pub limit: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TargetFailure {
    #[prost(
        oneof = "target_failure::Failure",
        tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10"
    )]
    pub failure: ::core::option::Option<target_failure::Failure>,
}
/// Nested message and enum types in `TargetFailure`.
pub mod target_failure {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Failure {
        #[prost(message, tag = "1")]
        MissingCapabilities(super::MissingCapabilities),
        #[prost(string, tag = "2")]
        MissingEvidence(::prost::alloc::string::String),
        #[prost(
            enumeration = "super::super::super::primitives::v1::CapabilityKind",
            tag = "3"
        )]
        UnsupportedFeature(i32),
        #[prost(string, tag = "4")]
        CorruptMetadata(::prost::alloc::string::String),
        #[prost(string, tag = "5")]
        Conflicted(::prost::alloc::string::String),
        #[prost(string, tag = "6")]
        Cancelled(::prost::alloc::string::String),
        #[prost(message, tag = "7")]
        ResourceLimit(super::ResourceLimit),
        #[prost(message, tag = "8")]
        IoUnavailable(super::super::super::primitives::v1::Empty),
        #[prost(message, tag = "9")]
        DeadlineExceeded(super::super::super::primitives::v1::Empty),
        #[prost(message, tag = "10")]
        RequiredDependencyFailed(super::super::super::primitives::v1::Empty),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GoalFailure {
    #[prost(oneof = "goal_failure::Failure", tags = "1, 2, 3, 4, 5, 6")]
    pub failure: ::core::option::Option<goal_failure::Failure>,
}
/// Nested message and enum types in `GoalFailure`.
pub mod goal_failure {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Failure {
        #[prost(string, tag = "1")]
        MissingProducer(::prost::alloc::string::String),
        #[prost(string, tag = "2")]
        UnsupportedPlatform(::prost::alloc::string::String),
        #[prost(message, tag = "3")]
        UnsupportedScope(super::super::super::primitives::v1::Empty),
        #[prost(message, tag = "4")]
        UnsupportedGoal(super::super::super::primitives::v1::Empty),
        #[prost(message, tag = "5")]
        IncompleteOutput(super::super::super::primitives::v1::Empty),
        #[prost(message, tag = "6")]
        Target(super::TargetFailure),
    }
}
// @@protoc_insertion_point(module)
