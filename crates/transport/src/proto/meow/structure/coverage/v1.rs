// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TargetCoverage {
    #[prost(oneof = "target_coverage::Coverage", tags = "1, 2, 3, 4, 5, 6")]
    pub coverage: ::core::option::Option<target_coverage::Coverage>,
}
/// Nested message and enum types in `TargetCoverage`.
pub mod target_coverage {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Coverage {
        #[prost(message, tag = "1")]
        Unresolved(super::super::super::selectors::v1::TargetSelector),
        #[prost(message, tag = "2")]
        Bytes(super::super::bytes::v1::ByteCoverage),
        #[prost(message, tag = "3")]
        Namespace(super::super::namespace::v1::NamespaceCoverage),
        #[prost(message, tag = "4")]
        Keys(super::super::keys::v1::KeyCoverage),
        #[prost(message, tag = "5")]
        Events(super::super::events::v1::EventCoverage),
        #[prost(message, tag = "6")]
        Runtime(super::super::runtime::v1::RuntimeCoverage),
    }
}
// @@protoc_insertion_point(module)
