// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SnapshotRequest {
    #[prost(uint32, optional, tag = "1")]
    pub limit: ::core::option::Option<u32>,
    #[prost(string, tag = "3")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "4")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ProofRequest {
    #[prost(string, tag = "1")]
    pub batch_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub sequence: u64,
    #[prost(string, tag = "3")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SealRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Entry {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub scope_key: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub case_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "4")]
    pub audit_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub sequence: u64,
    #[prost(string, tag = "6")]
    pub actor_id: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub action: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub resource_type: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "9")]
    pub resource_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "10")]
    pub details: ::prost::alloc::string::String,
    #[prost(string, tag = "11")]
    pub previous_hash: ::prost::alloc::string::String,
    #[prost(string, tag = "12")]
    pub entry_hash: ::prost::alloc::string::String,
    #[prost(string, tag = "13")]
    pub created_at: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Batch {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub scope_key: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub case_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, tag = "4")]
    pub start_sequence: u64,
    #[prost(uint64, tag = "5")]
    pub end_sequence: u64,
    #[prost(uint64, tag = "6")]
    pub entry_count: u64,
    #[prost(string, tag = "7")]
    pub merkle_root: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub head_hash: ::prost::alloc::string::String,
    #[prost(string, tag = "9")]
    pub created_at: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BatchVerification {
    #[prost(bool, tag = "1")]
    pub valid: bool,
    #[prost(uint64, tag = "2")]
    pub batch_count: u64,
    #[prost(string, optional, tag = "3")]
    pub first_error: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Verification {
    #[prost(bool, tag = "1")]
    pub valid: bool,
    #[prost(uint64, tag = "2")]
    pub entry_count: u64,
    #[prost(string, optional, tag = "3")]
    pub head_hash: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub first_error: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "5")]
    pub batches: ::core::option::Option<BatchVerification>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Snapshot {
    #[prost(message, repeated, tag = "1")]
    pub entries: ::prost::alloc::vec::Vec<Entry>,
    #[prost(message, repeated, tag = "2")]
    pub batches: ::prost::alloc::vec::Vec<Batch>,
    #[prost(message, optional, tag = "3")]
    pub verification: ::core::option::Option<Verification>,
    #[prost(string, tag = "4")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub snapshot_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "6")]
    pub head_sequence: u64,
    #[prost(string, optional, tag = "7")]
    pub head_hash: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ProofStep {
    #[prost(string, tag = "1")]
    pub sibling_hash: ::prost::alloc::string::String,
    #[prost(bool, tag = "2")]
    pub sibling_on_left: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Proof {
    #[prost(message, optional, tag = "1")]
    pub batch: ::core::option::Option<Batch>,
    #[prost(uint64, tag = "2")]
    pub sequence: u64,
    #[prost(string, tag = "3")]
    pub entry_hash: ::prost::alloc::string::String,
    #[prost(uint64, tag = "4")]
    pub leaf_index: u64,
    #[prost(uint64, tag = "5")]
    pub leaf_count: u64,
    #[prost(message, repeated, tag = "6")]
    pub steps: ::prost::alloc::vec::Vec<ProofStep>,
    #[prost(string, tag = "7")]
    pub merkle_root: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SnapshotResponse {
    #[prost(oneof = "snapshot_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<snapshot_response::Result>,
}
/// Nested message and enum types in `SnapshotResponse`.
pub mod snapshot_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::Snapshot),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SealResponse {
    #[prost(oneof = "seal_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<seal_response::Result>,
}
/// Nested message and enum types in `SealResponse`.
pub mod seal_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::SealedBatch),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SealedBatch {
    #[prost(message, optional, tag = "1")]
    pub value: ::core::option::Option<Batch>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ProofResponse {
    #[prost(oneof = "proof_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<proof_response::Result>,
}
/// Nested message and enum types in `ProofResponse`.
pub mod proof_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::Proof),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
