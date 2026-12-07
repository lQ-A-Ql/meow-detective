// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ByteCoverage {
    #[prost(uint64, tag = "1")]
    pub target_size: u64,
    #[prost(message, repeated, tag = "2")]
    pub requested: ::prost::alloc::vec::Vec<super::super::super::primitives::v1::ByteRange>,
    #[prost(message, repeated, tag = "3")]
    pub verified: ::prost::alloc::vec::Vec<super::super::super::primitives::v1::ByteRange>,
    #[prost(message, repeated, tag = "4")]
    pub native_holes: ::prost::alloc::vec::Vec<super::super::super::primitives::v1::ByteRange>,
    #[prost(message, repeated, tag = "5")]
    pub unknown: ::prost::alloc::vec::Vec<super::super::super::primitives::v1::ByteRange>,
    #[prost(message, repeated, tag = "6")]
    pub unreadable: ::prost::alloc::vec::Vec<super::super::super::primitives::v1::ByteRange>,
}
// @@protoc_insertion_point(module)
