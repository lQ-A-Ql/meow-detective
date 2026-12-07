// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReceiptRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub receipt_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AttemptReference {
    #[prost(string, tag = "1")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub owner: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeReadPlanReference {
    #[prost(string, tag = "1")]
    pub sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub root_operation_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeReadTraceReference {
    #[prost(string, tag = "1")]
    pub storage_identity_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub trace_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub manifest_sha256: ::prost::alloc::string::String,
    #[prost(uint64, tag = "4")]
    pub manifest_bytes: u64,
    #[prost(message, optional, tag = "5")]
    pub selected_plan: ::core::option::Option<NativeReadPlanReference>,
    #[prost(uint64, tag = "6")]
    pub event_count: u64,
    #[prost(uint64, tag = "7")]
    pub plan_count: u64,
    #[prost(uint64, tag = "8")]
    pub page_count: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct VerificationReceipt {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub source_revision: ::core::option::Option<super::super::super::common::v1::SourceRevisionRef>,
    #[prost(message, repeated, tag = "3")]
    pub dependency_revisions:
        ::prost::alloc::vec::Vec<super::super::super::common::v1::SourceRevisionRef>,
    #[prost(string, tag = "4")]
    pub scope_fingerprint: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub generation_identity: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub target_fingerprint: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub adapter_version: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub policy_version: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "9")]
    pub ranges: ::prost::alloc::vec::Vec<super::super::primitives::v1::ByteRange>,
    #[prost(uint64, tag = "10")]
    pub bytes_verified: u64,
    #[prost(string, tag = "11")]
    pub output_sha256: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "12")]
    pub expected_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "13")]
    pub verification: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "14")]
    pub attempt: ::core::option::Option<AttemptReference>,
    #[prost(message, optional, tag = "15")]
    pub native_trace: ::core::option::Option<NativeReadTraceReference>,
    #[prost(uint64, tag = "16")]
    pub target_size: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SnapshotReceipt {
    #[prost(message, optional, tag = "1")]
    pub source_revision: ::core::option::Option<super::super::super::common::v1::SourceRevisionRef>,
    #[prost(message, repeated, tag = "2")]
    pub dependency_revisions:
        ::prost::alloc::vec::Vec<super::super::super::common::v1::SourceRevisionRef>,
    #[prost(string, tag = "3")]
    pub target_id: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "4")]
    pub input_capability_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub generation_identity: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub scope_fingerprint: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub output_sha256: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "8")]
    pub attempt: ::core::option::Option<AttemptReference>,
    #[prost(string, tag = "9")]
    pub verifier_id: ::prost::alloc::string::String,
    #[prost(string, tag = "10")]
    pub policy_version: ::prost::alloc::string::String,
    #[prost(string, tag = "11")]
    pub id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StructureReceipt {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(oneof = "structure_receipt::Receipt", tags = "4, 5")]
    pub receipt: ::core::option::Option<structure_receipt::Receipt>,
}
/// Nested message and enum types in `StructureReceipt`.
pub mod structure_receipt {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Receipt {
        #[prost(message, tag = "4")]
        Range(super::VerificationReceipt),
        #[prost(message, tag = "5")]
        Snapshot(super::SnapshotReceipt),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReceiptResponse {
    #[prost(oneof = "receipt_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<receipt_response::Result>,
}
/// Nested message and enum types in `ReceiptResponse`.
pub mod receipt_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::StructureReceipt),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
