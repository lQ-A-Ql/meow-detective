// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PartitionDigestTarget {
    #[prost(message, optional, tag = "1")]
    pub source_revision: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
    #[prost(uint32, tag = "2")]
    pub partition_index: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DigestRequest {
    #[prost(enumeration = "DigestAlgorithm", tag = "1")]
    pub algorithm: i32,
    #[prost(bool, tag = "2")]
    pub force_recompute: bool,
    #[prost(oneof = "digest_request::Target", tags = "3, 4, 5, 6, 7, 8")]
    pub target: ::core::option::Option<digest_request::Target>,
}
/// Nested message and enum types in `DigestRequest`.
pub mod digest_request {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Target {
        #[prost(message, tag = "3")]
        ContainerFile(super::super::super::common::v1::SourceRevisionRef),
        #[prost(message, tag = "4")]
        ContainerSet(super::super::super::common::v1::SourceRevisionRef),
        #[prost(message, tag = "5")]
        LogicalDisk(super::super::super::common::v1::SourceRevisionRef),
        #[prost(message, tag = "6")]
        Partition(super::PartitionDigestTarget),
        #[prost(message, tag = "7")]
        File(super::super::super::evidence::v1::EvidenceRef),
        #[prost(message, tag = "8")]
        DerivedEvidence(super::super::super::common::v1::SourceRevisionRef),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceDigest {
    #[prost(enumeration = "DigestScope", tag = "1")]
    pub scope: i32,
    #[prost(enumeration = "DigestAlgorithm", tag = "2")]
    pub algorithm: i32,
    #[prost(string, tag = "3")]
    pub value: ::prost::alloc::string::String,
    #[prost(uint64, tag = "4")]
    pub byte_length: u64,
    #[prost(enumeration = "DigestStatus", tag = "5")]
    pub status: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum DigestScope {
    Unspecified = 0,
    ContainerFile = 1,
    ContainerSet = 2,
    LogicalDisk = 3,
    Partition = 4,
    File = 5,
    DerivedEvidence = 6,
}
impl DigestScope {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            DigestScope::Unspecified => "DIGEST_SCOPE_UNSPECIFIED",
            DigestScope::ContainerFile => "DIGEST_SCOPE_CONTAINER_FILE",
            DigestScope::ContainerSet => "DIGEST_SCOPE_CONTAINER_SET",
            DigestScope::LogicalDisk => "DIGEST_SCOPE_LOGICAL_DISK",
            DigestScope::Partition => "DIGEST_SCOPE_PARTITION",
            DigestScope::File => "DIGEST_SCOPE_FILE",
            DigestScope::DerivedEvidence => "DIGEST_SCOPE_DERIVED_EVIDENCE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "DIGEST_SCOPE_UNSPECIFIED" => Some(Self::Unspecified),
            "DIGEST_SCOPE_CONTAINER_FILE" => Some(Self::ContainerFile),
            "DIGEST_SCOPE_CONTAINER_SET" => Some(Self::ContainerSet),
            "DIGEST_SCOPE_LOGICAL_DISK" => Some(Self::LogicalDisk),
            "DIGEST_SCOPE_PARTITION" => Some(Self::Partition),
            "DIGEST_SCOPE_FILE" => Some(Self::File),
            "DIGEST_SCOPE_DERIVED_EVIDENCE" => Some(Self::DerivedEvidence),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum DigestAlgorithm {
    Unspecified = 0,
    Md5 = 1,
    Sha1 = 2,
    Sha256 = 3,
    Sm3 = 4,
}
impl DigestAlgorithm {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            DigestAlgorithm::Unspecified => "DIGEST_ALGORITHM_UNSPECIFIED",
            DigestAlgorithm::Md5 => "DIGEST_ALGORITHM_MD5",
            DigestAlgorithm::Sha1 => "DIGEST_ALGORITHM_SHA1",
            DigestAlgorithm::Sha256 => "DIGEST_ALGORITHM_SHA256",
            DigestAlgorithm::Sm3 => "DIGEST_ALGORITHM_SM3",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "DIGEST_ALGORITHM_UNSPECIFIED" => Some(Self::Unspecified),
            "DIGEST_ALGORITHM_MD5" => Some(Self::Md5),
            "DIGEST_ALGORITHM_SHA1" => Some(Self::Sha1),
            "DIGEST_ALGORITHM_SHA256" => Some(Self::Sha256),
            "DIGEST_ALGORITHM_SM3" => Some(Self::Sm3),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum DigestStatus {
    Unspecified = 0,
    Running = 1,
    Completed = 2,
    Cancelled = 3,
    Failed = 4,
}
impl DigestStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            DigestStatus::Unspecified => "DIGEST_STATUS_UNSPECIFIED",
            DigestStatus::Running => "DIGEST_STATUS_RUNNING",
            DigestStatus::Completed => "DIGEST_STATUS_COMPLETED",
            DigestStatus::Cancelled => "DIGEST_STATUS_CANCELLED",
            DigestStatus::Failed => "DIGEST_STATUS_FAILED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "DIGEST_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "DIGEST_STATUS_RUNNING" => Some(Self::Running),
            "DIGEST_STATUS_COMPLETED" => Some(Self::Completed),
            "DIGEST_STATUS_CANCELLED" => Some(Self::Cancelled),
            "DIGEST_STATUS_FAILED" => Some(Self::Failed),
            _ => None,
        }
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DigestResult {
    #[prost(message, optional, tag = "1")]
    pub digest: ::core::option::Option<EvidenceDigest>,
    #[prost(string, tag = "2")]
    pub input_fingerprint: ::prost::alloc::string::String,
    #[prost(bool, tag = "3")]
    pub stale: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DigestResults {
    #[prost(message, repeated, tag = "1")]
    pub results: ::prost::alloc::vec::Vec<DigestResult>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListDigestResultsRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub file_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "4")]
    pub partition_index: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListDigestResultsResponse {
    #[prost(oneof = "list_digest_results_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<list_digest_results_response::Result>,
}
/// Nested message and enum types in `ListDigestResultsResponse`.
pub mod list_digest_results_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::DigestResults),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
