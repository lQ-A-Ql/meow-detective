// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunDeletedRecoveryRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, optional, tag = "3")]
    pub partition_index: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListDeletedRecoveriesRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
    #[prost(uint64, tag = "4")]
    pub offset: u64,
    #[prost(uint32, tag = "5")]
    pub limit: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchDeletedRecoveriesByHashRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub hash: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadDeletedRecoveryRangeRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub recovery_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "4")]
    pub offset: u64,
    #[prost(uint32, tag = "5")]
    pub length: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExportDeletedRecoveryRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub recovery_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub destination_path: ::prost::alloc::string::String,
    #[prost(bool, tag = "5")]
    pub overwrite: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RecoveryProvenanceRange {
    #[prost(uint32, tag = "1")]
    pub ordinal: u32,
    #[prost(string, tag = "2")]
    pub range_role: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_kind: ::prost::alloc::string::String,
    #[prost(uint64, tag = "4")]
    pub logical_offset: u64,
    #[prost(uint64, tag = "5")]
    pub source_offset: u64,
    #[prost(uint64, optional, tag = "6")]
    pub physical_offset: ::core::option::Option<u64>,
    #[prost(uint64, tag = "7")]
    pub length: u64,
    #[prost(enumeration = "RecoveryAllocationState", tag = "8")]
    pub allocation_state: i32,
    #[prost(string, optional, tag = "9")]
    pub sha256: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RecoveryIssue {
    #[prost(uint32, tag = "1")]
    pub ordinal: u32,
    #[prost(enumeration = "RecoveryIssueSeverity", tag = "2")]
    pub severity: i32,
    #[prost(string, tag = "3")]
    pub code: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub message: ::prost::alloc::string::String,
    #[prost(uint64, optional, tag = "5")]
    pub log_offset: ::core::option::Option<u64>,
    #[prost(uint64, optional, tag = "6")]
    pub sequence: ::core::option::Option<u64>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DeletedFileRecovery {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
    #[prost(string, tag = "4")]
    pub filesystem_type: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub filesystem_uuid: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub inode: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "7")]
    pub original_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub entry_type: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "9")]
    pub mode: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "10")]
    pub mft_sequence: ::core::option::Option<u32>,
    #[prost(uint64, optional, tag = "11")]
    pub deleted_at_unix: ::core::option::Option<u64>,
    #[prost(uint64, tag = "12")]
    pub declared_size: u64,
    #[prost(uint64, tag = "13")]
    pub recoverable_bytes: u64,
    #[prost(enumeration = "RecoveryCompleteness", tag = "14")]
    pub completeness: i32,
    #[prost(enumeration = "RecoveryAllocationState", tag = "15")]
    pub allocation_state: i32,
    #[prost(string, tag = "16")]
    pub recovery_method: ::prost::alloc::string::String,
    #[prost(double, tag = "17")]
    pub confidence: f64,
    #[prost(string, optional, tag = "18")]
    pub transaction_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "19")]
    pub log_sequence: ::core::option::Option<u64>,
    #[prost(uint64, optional, tag = "20")]
    pub log_cycle: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "21")]
    pub content_md5: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "22")]
    pub content_sha1: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "23")]
    pub content_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "24")]
    pub provenance_ranges: ::prost::alloc::vec::Vec<RecoveryProvenanceRange>,
    #[prost(string, repeated, tag = "25")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DeletedRecoveryScan {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
    #[prost(string, tag = "4")]
    pub filesystem_type: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub filesystem_uuid: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub parser_version: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub log_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub snapshot_identity_sha256: ::prost::alloc::string::String,
    #[prost(enumeration = "RecoveryScanState", tag = "9")]
    pub state: i32,
    #[prost(uint64, tag = "10")]
    pub transaction_count: u64,
    #[prost(uint64, tag = "11")]
    pub candidate_count: u64,
    #[prost(string, repeated, tag = "12")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "13")]
    pub started_at: ::prost::alloc::string::String,
    #[prost(string, tag = "14")]
    pub completed_at: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "15")]
    pub issues: ::prost::alloc::vec::Vec<RecoveryIssue>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DeletedRecoveryPage {
    #[prost(message, optional, tag = "1")]
    pub scan: ::core::option::Option<DeletedRecoveryScan>,
    #[prost(message, repeated, tag = "2")]
    pub recoveries: ::prost::alloc::vec::Vec<DeletedFileRecovery>,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(uint32, tag = "4")]
    pub limit: u32,
    #[prost(uint64, tag = "5")]
    pub total: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DeletedRecoveryHashSearch {
    #[prost(enumeration = "RecoveryHashAlgorithm", tag = "1")]
    pub algorithm: i32,
    #[prost(string, tag = "2")]
    pub normalized_hash: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "3")]
    pub matches: ::prost::alloc::vec::Vec<DeletedFileRecovery>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DeletedRecoveryFailure {
    #[prost(uint32, tag = "1")]
    pub partition_index: u32,
    #[prost(string, tag = "2")]
    pub filesystem_type: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub code: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub message: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DeletedRecoveryRun {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "2")]
    pub scans: ::prost::alloc::vec::Vec<DeletedRecoveryScan>,
    #[prost(message, repeated, tag = "3")]
    pub failures: ::prost::alloc::vec::Vec<DeletedRecoveryFailure>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DeletedRecoveryContentRange {
    #[prost(string, tag = "1")]
    pub recovery_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub offset: u64,
    #[prost(bytes = "vec", tag = "3")]
    pub data: ::prost::alloc::vec::Vec<u8>,
    #[prost(uint32, tag = "4")]
    pub bytes_read: u32,
    #[prost(uint64, tag = "5")]
    pub declared_size: u64,
    #[prost(bool, tag = "6")]
    pub eof: bool,
    #[prost(uint32, repeated, tag = "7")]
    pub verified_range_ordinals: ::prost::alloc::vec::Vec<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DeletedRecoveryExport {
    #[prost(string, tag = "1")]
    pub recovery_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub bytes_written: u64,
    #[prost(string, tag = "3")]
    pub sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListDeletedRecoveriesResponse {
    #[prost(oneof = "list_deleted_recoveries_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<list_deleted_recoveries_response::Result>,
}
/// Nested message and enum types in `ListDeletedRecoveriesResponse`.
pub mod list_deleted_recoveries_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::DeletedRecoveryPage),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SearchDeletedRecoveriesByHashResponse {
    #[prost(
        oneof = "search_deleted_recoveries_by_hash_response::Result",
        tags = "1, 2"
    )]
    pub result: ::core::option::Option<search_deleted_recoveries_by_hash_response::Result>,
}
/// Nested message and enum types in `SearchDeletedRecoveriesByHashResponse`.
pub mod search_deleted_recoveries_by_hash_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::DeletedRecoveryHashSearch),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunDeletedRecoveryResponse {
    #[prost(oneof = "run_deleted_recovery_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<run_deleted_recovery_response::Result>,
}
/// Nested message and enum types in `RunDeletedRecoveryResponse`.
pub mod run_deleted_recovery_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::DeletedRecoveryRun),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadDeletedRecoveryRangeResponse {
    #[prost(oneof = "read_deleted_recovery_range_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<read_deleted_recovery_range_response::Result>,
}
/// Nested message and enum types in `ReadDeletedRecoveryRangeResponse`.
pub mod read_deleted_recovery_range_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::DeletedRecoveryContentRange),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExportDeletedRecoveryResponse {
    #[prost(oneof = "export_deleted_recovery_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<export_deleted_recovery_response::Result>,
}
/// Nested message and enum types in `ExportDeletedRecoveryResponse`.
pub mod export_deleted_recovery_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::DeletedRecoveryExport),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum RecoveryScanState {
    Unspecified = 0,
    Complete = 1,
    Partial = 2,
    Failed = 3,
}
impl RecoveryScanState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            RecoveryScanState::Unspecified => "RECOVERY_SCAN_STATE_UNSPECIFIED",
            RecoveryScanState::Complete => "RECOVERY_SCAN_STATE_COMPLETE",
            RecoveryScanState::Partial => "RECOVERY_SCAN_STATE_PARTIAL",
            RecoveryScanState::Failed => "RECOVERY_SCAN_STATE_FAILED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "RECOVERY_SCAN_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "RECOVERY_SCAN_STATE_COMPLETE" => Some(Self::Complete),
            "RECOVERY_SCAN_STATE_PARTIAL" => Some(Self::Partial),
            "RECOVERY_SCAN_STATE_FAILED" => Some(Self::Failed),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum RecoveryCompleteness {
    Unspecified = 0,
    MetadataOnly = 1,
    Partial = 2,
    Complete = 3,
}
impl RecoveryCompleteness {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            RecoveryCompleteness::Unspecified => "RECOVERY_COMPLETENESS_UNSPECIFIED",
            RecoveryCompleteness::MetadataOnly => "RECOVERY_COMPLETENESS_METADATA_ONLY",
            RecoveryCompleteness::Partial => "RECOVERY_COMPLETENESS_PARTIAL",
            RecoveryCompleteness::Complete => "RECOVERY_COMPLETENESS_COMPLETE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "RECOVERY_COMPLETENESS_UNSPECIFIED" => Some(Self::Unspecified),
            "RECOVERY_COMPLETENESS_METADATA_ONLY" => Some(Self::MetadataOnly),
            "RECOVERY_COMPLETENESS_PARTIAL" => Some(Self::Partial),
            "RECOVERY_COMPLETENESS_COMPLETE" => Some(Self::Complete),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum RecoveryAllocationState {
    Unspecified = 0,
    Unverified = 1,
    Free = 2,
    Allocated = 3,
    PartiallyOverwritten = 4,
}
impl RecoveryAllocationState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            RecoveryAllocationState::Unspecified => "RECOVERY_ALLOCATION_STATE_UNSPECIFIED",
            RecoveryAllocationState::Unverified => "RECOVERY_ALLOCATION_STATE_UNVERIFIED",
            RecoveryAllocationState::Free => "RECOVERY_ALLOCATION_STATE_FREE",
            RecoveryAllocationState::Allocated => "RECOVERY_ALLOCATION_STATE_ALLOCATED",
            RecoveryAllocationState::PartiallyOverwritten => {
                "RECOVERY_ALLOCATION_STATE_PARTIALLY_OVERWRITTEN"
            }
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "RECOVERY_ALLOCATION_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "RECOVERY_ALLOCATION_STATE_UNVERIFIED" => Some(Self::Unverified),
            "RECOVERY_ALLOCATION_STATE_FREE" => Some(Self::Free),
            "RECOVERY_ALLOCATION_STATE_ALLOCATED" => Some(Self::Allocated),
            "RECOVERY_ALLOCATION_STATE_PARTIALLY_OVERWRITTEN" => Some(Self::PartiallyOverwritten),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum RecoveryIssueSeverity {
    Unspecified = 0,
    Info = 1,
    Warning = 2,
    Error = 3,
}
impl RecoveryIssueSeverity {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            RecoveryIssueSeverity::Unspecified => "RECOVERY_ISSUE_SEVERITY_UNSPECIFIED",
            RecoveryIssueSeverity::Info => "RECOVERY_ISSUE_SEVERITY_INFO",
            RecoveryIssueSeverity::Warning => "RECOVERY_ISSUE_SEVERITY_WARNING",
            RecoveryIssueSeverity::Error => "RECOVERY_ISSUE_SEVERITY_ERROR",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "RECOVERY_ISSUE_SEVERITY_UNSPECIFIED" => Some(Self::Unspecified),
            "RECOVERY_ISSUE_SEVERITY_INFO" => Some(Self::Info),
            "RECOVERY_ISSUE_SEVERITY_WARNING" => Some(Self::Warning),
            "RECOVERY_ISSUE_SEVERITY_ERROR" => Some(Self::Error),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum RecoveryHashAlgorithm {
    Unspecified = 0,
    Md5 = 1,
    Sha1 = 2,
    Sha256 = 3,
}
impl RecoveryHashAlgorithm {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            RecoveryHashAlgorithm::Unspecified => "RECOVERY_HASH_ALGORITHM_UNSPECIFIED",
            RecoveryHashAlgorithm::Md5 => "RECOVERY_HASH_ALGORITHM_MD5",
            RecoveryHashAlgorithm::Sha1 => "RECOVERY_HASH_ALGORITHM_SHA1",
            RecoveryHashAlgorithm::Sha256 => "RECOVERY_HASH_ALGORITHM_SHA256",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "RECOVERY_HASH_ALGORITHM_UNSPECIFIED" => Some(Self::Unspecified),
            "RECOVERY_HASH_ALGORITHM_MD5" => Some(Self::Md5),
            "RECOVERY_HASH_ALGORITHM_SHA1" => Some(Self::Sha1),
            "RECOVERY_HASH_ALGORITHM_SHA256" => Some(Self::Sha256),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
