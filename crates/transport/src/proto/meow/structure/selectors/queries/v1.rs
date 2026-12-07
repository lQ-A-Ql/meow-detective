// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KeyBound {
    #[prost(bytes = "vec", tag = "1")]
    pub key: ::prost::alloc::vec::Vec<u8>,
    #[prost(bool, tag = "2")]
    pub inclusive: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KeyOrdering {
    #[prost(oneof = "key_ordering::Ordering", tags = "1, 2")]
    pub ordering: ::core::option::Option<key_ordering::Ordering>,
}
/// Nested message and enum types in `KeyOrdering`.
pub mod key_ordering {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Ordering {
        #[prost(message, tag = "1")]
        Bytewise(super::super::super::super::primitives::v1::Empty),
        #[prost(string, tag = "2")]
        NativeComparatorId(::prost::alloc::string::String),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KeyInterval {
    #[prost(message, optional, tag = "1")]
    pub lower: ::core::option::Option<KeyBound>,
    #[prost(message, optional, tag = "2")]
    pub upper: ::core::option::Option<KeyBound>,
    #[prost(message, optional, tag = "3")]
    pub ordering: ::core::option::Option<KeyOrdering>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KeyRange {
    #[prost(oneof = "key_range::Range", tags = "1, 2, 3")]
    pub range: ::core::option::Option<key_range::Range>,
}
/// Nested message and enum types in `KeyRange`.
pub mod key_range {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Range {
        #[prost(message, tag = "1")]
        All(super::super::super::super::primitives::v1::Empty),
        #[prost(bytes, tag = "2")]
        Exact(::prost::alloc::vec::Vec<u8>),
        #[prost(message, tag = "3")]
        Interval(super::KeyInterval),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativePredicate {
    #[prost(string, tag = "1")]
    pub predicate_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub value: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NamespaceFilter {
    #[prost(oneof = "namespace_filter::Filter", tags = "1, 2, 3, 4")]
    pub filter: ::core::option::Option<namespace_filter::Filter>,
}
/// Nested message and enum types in `NamespaceFilter`.
pub mod namespace_filter {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Filter {
        #[prost(string, tag = "1")]
        NamePrefix(::prost::alloc::string::String),
        #[prost(string, tag = "2")]
        PathPrefix(::prost::alloc::string::String),
        #[prost(string, tag = "3")]
        EntryKind(::prost::alloc::string::String),
        #[prost(message, tag = "4")]
        NativePredicate(super::NativePredicate),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NamespaceOrdering {
    #[prost(oneof = "namespace_ordering::Ordering", tags = "1, 2, 3")]
    pub ordering: ::core::option::Option<namespace_ordering::Ordering>,
}
/// Nested message and enum types in `NamespaceOrdering`.
pub mod namespace_ordering {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Ordering {
        #[prost(string, tag = "1")]
        NativeOrderingId(::prost::alloc::string::String),
        #[prost(message, tag = "2")]
        NameAscending(super::super::super::super::primitives::v1::Empty),
        #[prost(message, tag = "3")]
        NameDescending(super::super::super::super::primitives::v1::Empty),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NamespaceQuery {
    #[prost(message, repeated, tag = "1")]
    pub filters: ::prost::alloc::vec::Vec<NamespaceFilter>,
    #[prost(string, repeated, tag = "2")]
    pub fields: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "3")]
    pub ordering: ::core::option::Option<NamespaceOrdering>,
    #[prost(uint32, tag = "4")]
    pub page_size: u32,
    #[prost(string, optional, tag = "5")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SequenceRange {
    #[prost(uint64, optional, tag = "1")]
    pub first: ::core::option::Option<u64>,
    #[prost(uint64, optional, tag = "2")]
    pub last_inclusive: ::core::option::Option<u64>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EventTimeRange {
    #[prost(string, tag = "1")]
    pub clock: ::prost::alloc::string::String,
    #[prost(sint64, tag = "2")]
    pub start_unix_ms: i64,
    #[prost(sint64, tag = "3")]
    pub end_unix_ms: i64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RuntimeRegion {
    #[prost(uint64, optional, tag = "1")]
    pub process_id: ::core::option::Option<u64>,
    #[prost(string, tag = "2")]
    pub region_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub range: ::core::option::Option<super::super::super::primitives::v1::ByteRange>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RuntimeScope {
    #[prost(oneof = "runtime_scope::Scope", tags = "1, 2, 3")]
    pub scope: ::core::option::Option<runtime_scope::Scope>,
}
/// Nested message and enum types in `RuntimeScope`.
pub mod runtime_scope {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Scope {
        #[prost(message, tag = "1")]
        Snapshot(super::super::super::super::primitives::v1::Empty),
        #[prost(uint64, tag = "2")]
        ProcessId(u64),
        #[prost(message, tag = "3")]
        Region(super::RuntimeRegion),
    }
}
// @@protoc_insertion_point(module)
