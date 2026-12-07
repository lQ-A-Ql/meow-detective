// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MemoryRegion {
    #[prost(string, tag = "1")]
    pub process_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub range: ::core::option::Option<super::super::super::primitives::v1::ByteRange>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeState {
    #[prost(string, tag = "1")]
    pub native_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub native_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RuntimeComponent {
    #[prost(oneof = "runtime_component::Component", tags = "1, 2, 3")]
    pub component: ::core::option::Option<runtime_component::Component>,
}
/// Nested message and enum types in `RuntimeComponent`.
pub mod runtime_component {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Component {
        #[prost(string, tag = "1")]
        ProcessId(::prost::alloc::string::String),
        #[prost(message, tag = "2")]
        MemoryRegion(super::MemoryRegion),
        #[prost(message, tag = "3")]
        NativeState(super::NativeState),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RuntimeCoverage {
    #[prost(message, optional, tag = "1")]
    pub context: ::core::option::Option<super::super::context::v1::CoverageContext>,
    #[prost(string, tag = "2")]
    pub snapshot_id: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "3")]
    pub requested: ::prost::alloc::vec::Vec<RuntimeComponent>,
    #[prost(message, repeated, tag = "4")]
    pub captured: ::prost::alloc::vec::Vec<RuntimeComponent>,
    #[prost(message, repeated, tag = "5")]
    pub not_captured: ::prost::alloc::vec::Vec<RuntimeComponent>,
    #[prost(message, repeated, tag = "6")]
    pub unavailable: ::prost::alloc::vec::Vec<RuntimeComponent>,
    #[prost(message, repeated, tag = "7")]
    pub unknown: ::prost::alloc::vec::Vec<RuntimeComponent>,
}
// @@protoc_insertion_point(module)
