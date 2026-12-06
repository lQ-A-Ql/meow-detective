// @generated
/// Immutable snapshot of the server-side read scope a client is reading from.
/// Clients may echo this value as an expectation; they may never construct an
/// authoritative binding of their own.
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceBinding {
    #[prost(message, optional, tag = "1")]
    pub capture: ::core::option::Option<super::super::common::v1::SourceCaptureRef>,
    /// Raw SHA-256 of the scope fingerprint, not its 64-character hex text.
    #[prost(bytes = "vec", tag = "2")]
    pub scope_fingerprint: ::prost::alloc::vec::Vec<u8>,
    #[prost(string, tag = "3")]
    pub generation_identity: ::prost::alloc::string::String,
    /// Server-sorted, de-duplicated revision set; always contains capture.source.
    #[prost(message, repeated, tag = "4")]
    pub dependencies: ::prost::alloc::vec::Vec<super::super::common::v1::SourceRevisionRef>,
}
// @@protoc_insertion_point(module)
