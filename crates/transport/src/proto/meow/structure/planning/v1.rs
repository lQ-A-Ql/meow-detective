// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeSequenceOrdering {
    #[prost(string, tag = "1")]
    pub domain: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub boundary_sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NamespaceKeyOrdering {
    #[prost(string, tag = "1")]
    pub snapshot: ::prost::alloc::string::String,
    #[prost(bool, tag = "2")]
    pub descending: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct OrderingRequirement {
    #[prost(oneof = "ordering_requirement::Ordering", tags = "1, 2, 3")]
    pub ordering: ::core::option::Option<ordering_requirement::Ordering>,
}
/// Nested message and enum types in `OrderingRequirement`.
pub mod ordering_requirement {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Ordering {
        #[prost(message, tag = "1")]
        Unordered(super::super::super::primitives::v1::Empty),
        #[prost(message, tag = "2")]
        NativeSequence(super::NativeSequenceOrdering),
        #[prost(message, tag = "3")]
        NamespaceKey(super::NamespaceKeyOrdering),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct WorkIdentity {
    #[prost(string, tag = "1")]
    pub operation_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub adapter_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub adapter_version: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub goal_id: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "5")]
    pub input_capability_versions: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub selector_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub version_witness_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub scope_witness_sha256: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "9")]
    pub ordering: ::core::option::Option<OrderingRequirement>,
    #[prost(string, tag = "10")]
    pub policy_version: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ActivitySubject {
    #[prost(oneof = "activity_subject::Subject", tags = "1, 2")]
    pub subject: ::core::option::Option<activity_subject::Subject>,
}
/// Nested message and enum types in `ActivitySubject`.
pub mod activity_subject {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Subject {
        #[prost(message, tag = "1")]
        Target(super::super::super::selectors::v1::TargetSelector),
        #[prost(message, tag = "2")]
        Source(super::super::super::super::common::v1::SourceCaptureRef),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StandardActivityPlan {
    #[prost(message, optional, tag = "1")]
    pub work: ::core::option::Option<WorkIdentity>,
    #[prost(string, tag = "2")]
    pub stage: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub subject: ::core::option::Option<ActivitySubject>,
    #[prost(string, tag = "4")]
    pub scope_id: ::prost::alloc::string::String,
    #[prost(
        enumeration = "super::super::primitives::v1::CapabilityKind",
        repeated,
        tag = "5"
    )]
    pub required_capabilities: ::prost::alloc::vec::Vec<i32>,
    #[prost(message, optional, tag = "6")]
    pub requested_coverage: ::core::option::Option<super::super::coverage::v1::TargetCoverage>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BootstrapDefinition {
    #[prost(uint32, tag = "1")]
    pub schema_version: u32,
    #[prost(message, optional, tag = "2")]
    pub input: ::core::option::Option<super::super::submission::v1::IntakeReference>,
    #[prost(string, tag = "3")]
    pub request_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub source_kind: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BootstrapActivityPlan {
    #[prost(uint32, tag = "1")]
    pub schema_version: u32,
    #[prost(message, optional, tag = "2")]
    pub work: ::core::option::Option<WorkIdentity>,
    #[prost(string, tag = "3")]
    pub stage: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub bootstrap: ::core::option::Option<BootstrapDefinition>,
    #[prost(string, tag = "5")]
    pub input_subject_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ActivityPlan {
    #[prost(oneof = "activity_plan::Plan", tags = "1, 2")]
    pub plan: ::core::option::Option<activity_plan::Plan>,
}
/// Nested message and enum types in `ActivityPlan`.
pub mod activity_plan {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Plan {
        #[prost(message, tag = "1")]
        Standard(super::StandardActivityPlan),
        #[prost(message, tag = "2")]
        Bootstrap(super::BootstrapActivityPlan),
    }
}
// @@protoc_insertion_point(module)
