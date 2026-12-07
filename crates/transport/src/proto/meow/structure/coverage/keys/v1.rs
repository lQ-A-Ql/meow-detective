// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeKey {
    #[prost(bytes = "vec", tag = "1")]
    pub native_key: ::prost::alloc::vec::Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    pub sort_key: ::prost::alloc::vec::Vec<u8>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KeyBoundary {
    #[prost(oneof = "key_boundary::Boundary", tags = "1, 2, 3, 4")]
    pub boundary: ::core::option::Option<key_boundary::Boundary>,
}
/// Nested message and enum types in `KeyBoundary`.
pub mod key_boundary {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Boundary {
        #[prost(message, tag = "1")]
        UnboundedStart(super::super::super::super::primitives::v1::Empty),
        #[prost(message, tag = "2")]
        Before(super::NativeKey),
        #[prost(message, tag = "3")]
        After(super::NativeKey),
        #[prost(message, tag = "4")]
        UnboundedEnd(super::super::super::super::primitives::v1::Empty),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeKeyRange {
    #[prost(message, optional, tag = "1")]
    pub lower: ::core::option::Option<KeyBoundary>,
    #[prost(message, optional, tag = "2")]
    pub upper: ::core::option::Option<KeyBoundary>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KeyOrdering {
    #[prost(string, tag = "1")]
    pub comparator_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub sort_key_encoding_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub witness_sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KeyCoverage {
    #[prost(message, optional, tag = "1")]
    pub context: ::core::option::Option<super::super::context::v1::CoverageContext>,
    #[prost(message, optional, tag = "2")]
    pub ordering: ::core::option::Option<KeyOrdering>,
    #[prost(message, repeated, tag = "3")]
    pub requested: ::prost::alloc::vec::Vec<NativeKeyRange>,
    #[prost(message, repeated, tag = "4")]
    pub verified: ::prost::alloc::vec::Vec<NativeKeyRange>,
    #[prost(message, repeated, tag = "5")]
    pub tombstones: ::prost::alloc::vec::Vec<NativeKeyRange>,
    #[prost(message, repeated, tag = "6")]
    pub unknown: ::prost::alloc::vec::Vec<NativeKeyRange>,
    #[prost(message, repeated, tag = "7")]
    pub unreadable: ::prost::alloc::vec::Vec<NativeKeyRange>,
}
// @@protoc_insertion_point(module)
