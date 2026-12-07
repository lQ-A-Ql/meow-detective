// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BlockTarget {
    #[prost(string, tag = "1")]
    pub view_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub range: ::core::option::Option<super::super::primitives::v1::ByteRange>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileTarget {
    #[prost(string, tag = "1")]
    pub view_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub namespace_snapshot: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub file_entry_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "4")]
    pub stream: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "5")]
    pub range: ::core::option::Option<super::super::primitives::v1::ByteRange>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ObjectTarget {
    #[prost(string, tag = "1")]
    pub view_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub native_namespace: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub object_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub object_version: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "5")]
    pub range: ::core::option::Option<super::super::primitives::v1::ByteRange>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KeyTarget {
    #[prost(string, tag = "1")]
    pub view_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub native_namespace: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub range: ::core::option::Option<super::queries::v1::KeyRange>,
    #[prost(message, optional, tag = "4")]
    pub boundary: ::core::option::Option<super::super::primitives::v1::VersionBoundary>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NamespaceTarget {
    #[prost(string, tag = "1")]
    pub view_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub namespace_snapshot: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub root_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub query: ::core::option::Option<super::queries::v1::NamespaceQuery>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EventTarget {
    #[prost(string, tag = "1")]
    pub view_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub sequence_domain: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub boundary: ::core::option::Option<super::super::primitives::v1::VersionBoundary>,
    #[prost(message, optional, tag = "4")]
    pub range: ::core::option::Option<super::queries::v1::SequenceRange>,
    #[prost(message, optional, tag = "5")]
    pub time: ::core::option::Option<super::queries::v1::EventTimeRange>,
    #[prost(string, tag = "6")]
    pub ordering: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RuntimeTarget {
    #[prost(string, tag = "1")]
    pub view_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub snapshot_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub state_kind: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub scope: ::core::option::Option<super::queries::v1::RuntimeScope>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TargetSelector {
    #[prost(oneof = "target_selector::Target", tags = "1, 2, 3, 4, 5, 6, 7")]
    pub target: ::core::option::Option<target_selector::Target>,
}
/// Nested message and enum types in `TargetSelector`.
pub mod target_selector {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Target {
        #[prost(message, tag = "1")]
        Block(super::BlockTarget),
        #[prost(message, tag = "2")]
        File(super::FileTarget),
        #[prost(message, tag = "3")]
        Object(super::ObjectTarget),
        #[prost(message, tag = "4")]
        Key(super::KeyTarget),
        #[prost(message, tag = "5")]
        Namespace(super::NamespaceTarget),
        #[prost(message, tag = "6")]
        Event(super::EventTarget),
        #[prost(message, tag = "7")]
        Runtime(super::RuntimeTarget),
    }
}
// @@protoc_insertion_point(module)
