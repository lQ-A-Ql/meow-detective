// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GenerationRef {
    #[prost(message, optional, tag = "1")]
    pub source_revision: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
    #[prost(string, tag = "2")]
    pub generation: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReceiptRef {
    #[prost(enumeration = "ReceiptKind", tag = "1")]
    pub kind: i32,
    #[prost(message, optional, tag = "2")]
    pub generation: ::core::option::Option<GenerationRef>,
    #[prost(string, tag = "3")]
    pub id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileEvidenceRef {
    #[prost(message, optional, tag = "1")]
    pub generation: ::core::option::Option<GenerationRef>,
    #[prost(string, tag = "2")]
    pub file_entry_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ArtifactEvidenceRef {
    #[prost(message, optional, tag = "1")]
    pub generation: ::core::option::Option<GenerationRef>,
    #[prost(string, tag = "2")]
    pub artifact_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TimelineEvidenceRef {
    #[prost(message, optional, tag = "1")]
    pub generation: ::core::option::Option<GenerationRef>,
    #[prost(string, tag = "2")]
    pub timeline_event_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StructureTargetRef {
    #[prost(message, optional, tag = "1")]
    pub generation: ::core::option::Option<GenerationRef>,
    #[prost(string, tag = "2")]
    pub target_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ObservationRef {
    #[prost(message, optional, tag = "1")]
    pub source_revision: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
    #[prost(string, tag = "2")]
    pub observation_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ObjectVersionRef {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub object_version_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AssertionRef {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub logical_key: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub version_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FindingRef {
    #[prost(message, optional, tag = "1")]
    pub generation: ::core::option::Option<GenerationRef>,
    #[prost(string, tag = "2")]
    pub finding_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReportRef {
    #[prost(message, optional, tag = "1")]
    pub generation: ::core::option::Option<GenerationRef>,
    #[prost(string, tag = "2")]
    pub report_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceRef {
    #[prost(
        oneof = "evidence_ref::Target",
        tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11"
    )]
    pub target: ::core::option::Option<evidence_ref::Target>,
}
/// Nested message and enum types in `EvidenceRef`.
pub mod evidence_ref {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Target {
        #[prost(message, tag = "1")]
        File(super::FileEvidenceRef),
        #[prost(message, tag = "2")]
        Artifact(super::ArtifactEvidenceRef),
        #[prost(message, tag = "3")]
        Timeline(super::TimelineEvidenceRef),
        #[prost(message, tag = "4")]
        SourceRevision(super::super::super::common::v1::SourceRevisionRef),
        #[prost(message, tag = "5")]
        StructureTarget(super::StructureTargetRef),
        #[prost(message, tag = "6")]
        Observation(super::ObservationRef),
        #[prost(message, tag = "7")]
        ObjectVersion(super::ObjectVersionRef),
        #[prost(message, tag = "8")]
        Assertion(super::AssertionRef),
        #[prost(message, tag = "9")]
        Receipt(super::ReceiptRef),
        #[prost(message, tag = "10")]
        Finding(super::FindingRef),
        #[prost(message, tag = "11")]
        Report(super::ReportRef),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ReceiptKind {
    Unspecified = 0,
    ReadVerification = 1,
    SnapshotAnalysis = 2,
    SourcePublication = 3,
    ObservationPublication = 4,
}
impl ReceiptKind {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ReceiptKind::Unspecified => "RECEIPT_KIND_UNSPECIFIED",
            ReceiptKind::ReadVerification => "RECEIPT_KIND_READ_VERIFICATION",
            ReceiptKind::SnapshotAnalysis => "RECEIPT_KIND_SNAPSHOT_ANALYSIS",
            ReceiptKind::SourcePublication => "RECEIPT_KIND_SOURCE_PUBLICATION",
            ReceiptKind::ObservationPublication => "RECEIPT_KIND_OBSERVATION_PUBLICATION",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "RECEIPT_KIND_UNSPECIFIED" => Some(Self::Unspecified),
            "RECEIPT_KIND_READ_VERIFICATION" => Some(Self::ReadVerification),
            "RECEIPT_KIND_SNAPSHOT_ANALYSIS" => Some(Self::SnapshotAnalysis),
            "RECEIPT_KIND_SOURCE_PUBLICATION" => Some(Self::SourcePublication),
            "RECEIPT_KIND_OBSERVATION_PUBLICATION" => Some(Self::ObservationPublication),
            _ => None,
        }
    }
}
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
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileTreeNode {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub depth: u32,
    #[prost(bool, tag = "4")]
    pub has_children: bool,
    #[prost(string, optional, tag = "5")]
    pub data_source_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub entry_type: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "7")]
    pub size: ::core::option::Option<u64>,
    #[prost(bool, tag = "8")]
    pub deleted: bool,
    #[prost(bool, tag = "9")]
    pub hidden: bool,
    #[prost(bool, tag = "10")]
    pub system: bool,
    #[prost(bool, tag = "11")]
    pub encrypted: bool,
    #[prost(string, optional, tag = "12")]
    pub node_type: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "13")]
    pub status: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "14")]
    pub expanded: ::core::option::Option<bool>,
    #[prost(bool, optional, tag = "15")]
    pub active: ::core::option::Option<bool>,
    #[prost(message, optional, tag = "16")]
    pub evidence_ref: ::core::option::Option<EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileEntryRow {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub parent_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "3")]
    pub path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub entry_type: ::prost::alloc::string::String,
    #[prost(uint64, optional, tag = "6")]
    pub size: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "7")]
    pub ext: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, tag = "8")]
    pub deleted: bool,
    #[prost(bool, tag = "9")]
    pub hidden: bool,
    #[prost(bool, tag = "10")]
    pub system: bool,
    #[prost(bool, tag = "11")]
    pub read_only: bool,
    #[prost(bool, tag = "12")]
    pub archive: bool,
    #[prost(uint32, optional, tag = "13")]
    pub unix_mode: ::core::option::Option<u32>,
    #[prost(bool, tag = "14")]
    pub encrypted: bool,
    #[prost(string, optional, tag = "15")]
    pub created_at: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "16")]
    pub modified_at: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "17")]
    pub accessed_at: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "18")]
    pub changed_at: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "19")]
    pub hash_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "20")]
    pub evidence_ref: ::core::option::Option<EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileTree {
    #[prost(message, repeated, tag = "1")]
    pub nodes: ::prost::alloc::vec::Vec<FileTreeNode>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileChildrenPage {
    #[prost(message, repeated, tag = "1")]
    pub children: ::prost::alloc::vec::Vec<FileTreeNode>,
    #[prost(uint64, tag = "2")]
    pub total_count: u64,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(uint32, tag = "4")]
    pub limit: u32,
    #[prost(bool, tag = "5")]
    pub truncated: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileRowsPage {
    #[prost(message, repeated, tag = "1")]
    pub rows: ::prost::alloc::vec::Vec<FileEntryRow>,
    #[prost(uint64, tag = "2")]
    pub total_count: u64,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(uint32, tag = "4")]
    pub limit: u32,
    #[prost(bool, tag = "5")]
    pub truncated: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileJumpContext {
    #[prost(message, optional, tag = "1")]
    pub target: ::core::option::Option<FileEntryRow>,
    #[prost(message, optional, tag = "2")]
    pub directory: ::core::option::Option<FileEntryRow>,
    #[prost(string, repeated, tag = "3")]
    pub ancestor_directory_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "4")]
    pub ancestor_nodes: ::prost::alloc::vec::Vec<FileTreeNode>,
    #[prost(bool, tag = "5")]
    pub ancestors_complete: bool,
    #[prost(uint64, tag = "6")]
    pub row_offset: u64,
    #[prost(bool, tag = "7")]
    pub requires_show_hidden: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileTreeRequest {
    #[prost(bool, tag = "1")]
    pub show_hidden: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileMetadataRequest {
    #[prost(string, tag = "1")]
    pub file_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileMetadataResponse {
    #[prost(oneof = "get_file_metadata_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_file_metadata_response::Result>,
}
/// Nested message and enum types in `GetFileMetadataResponse`.
pub mod get_file_metadata_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::FileEntryRow),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileChildrenRequest {
    #[prost(string, tag = "1")]
    pub parent_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub offset: u64,
    #[prost(uint32, optional, tag = "3")]
    pub limit: ::core::option::Option<u32>,
    #[prost(bool, tag = "4")]
    pub show_hidden: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileRowsRequest {
    #[prost(string, optional, tag = "1")]
    pub parent_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, tag = "2")]
    pub offset: u64,
    #[prost(uint32, optional, tag = "3")]
    pub limit: ::core::option::Option<u32>,
    #[prost(bool, tag = "4")]
    pub show_hidden: bool,
    #[prost(enumeration = "FileSortKey", tag = "5")]
    pub sort_key: i32,
    #[prost(enumeration = "FileSortDirection", tag = "6")]
    pub sort_direction: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileJumpContextRequest {
    #[prost(message, optional, tag = "1")]
    pub file_ref: ::core::option::Option<EvidenceRef>,
    #[prost(bool, tag = "2")]
    pub show_hidden: bool,
    #[prost(uint32, optional, tag = "3")]
    pub page_limit: ::core::option::Option<u32>,
    #[prost(enumeration = "FileSortKey", tag = "4")]
    pub sort_key: i32,
    #[prost(enumeration = "FileSortDirection", tag = "5")]
    pub sort_direction: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileTreeResponse {
    #[prost(oneof = "get_file_tree_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_file_tree_response::Result>,
}
/// Nested message and enum types in `GetFileTreeResponse`.
pub mod get_file_tree_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::FileTree),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileChildrenResponse {
    #[prost(oneof = "get_file_children_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_file_children_response::Result>,
}
/// Nested message and enum types in `GetFileChildrenResponse`.
pub mod get_file_children_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::FileChildrenPage),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileRowsResponse {
    #[prost(oneof = "get_file_rows_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_file_rows_response::Result>,
}
/// Nested message and enum types in `GetFileRowsResponse`.
pub mod get_file_rows_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::FileRowsPage),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileJumpContextResponse {
    #[prost(oneof = "get_file_jump_context_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_file_jump_context_response::Result>,
}
/// Nested message and enum types in `GetFileJumpContextResponse`.
pub mod get_file_jump_context_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::FileJumpContext),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExtractFileRequest {
    #[prost(string, tag = "1")]
    pub operation_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub file_ref: ::core::option::Option<EvidenceRef>,
    #[prost(string, tag = "3")]
    pub destination_path: ::prost::alloc::string::String,
    #[prost(bool, tag = "4")]
    pub overwrite: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileExtractionResult {
    #[prost(string, tag = "1")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub bytes_written: u64,
    #[prost(uint64, optional, tag = "3")]
    pub source_size: ::core::option::Option<u64>,
    #[prost(string, tag = "4")]
    pub sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub destination_file_name: ::prost::alloc::string::String,
    #[prost(bool, tag = "6")]
    pub size_verified: bool,
    #[prost(bool, tag = "7")]
    pub audit_persisted: bool,
    #[prost(string, optional, tag = "8")]
    pub warning: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExtractFileResponse {
    #[prost(oneof = "extract_file_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<extract_file_response::Result>,
}
/// Nested message and enum types in `ExtractFileResponse`.
pub mod extract_file_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::FileExtractionResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum FileSortKey {
    Unspecified = 0,
    Name = 1,
    Size = 2,
    ModifiedAt = 3,
    Ext = 4,
}
impl FileSortKey {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            FileSortKey::Unspecified => "FILE_SORT_KEY_UNSPECIFIED",
            FileSortKey::Name => "FILE_SORT_KEY_NAME",
            FileSortKey::Size => "FILE_SORT_KEY_SIZE",
            FileSortKey::ModifiedAt => "FILE_SORT_KEY_MODIFIED_AT",
            FileSortKey::Ext => "FILE_SORT_KEY_EXT",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "FILE_SORT_KEY_UNSPECIFIED" => Some(Self::Unspecified),
            "FILE_SORT_KEY_NAME" => Some(Self::Name),
            "FILE_SORT_KEY_SIZE" => Some(Self::Size),
            "FILE_SORT_KEY_MODIFIED_AT" => Some(Self::ModifiedAt),
            "FILE_SORT_KEY_EXT" => Some(Self::Ext),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum FileSortDirection {
    Unspecified = 0,
    Asc = 1,
    Desc = 2,
}
impl FileSortDirection {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            FileSortDirection::Unspecified => "FILE_SORT_DIRECTION_UNSPECIFIED",
            FileSortDirection::Asc => "FILE_SORT_DIRECTION_ASC",
            FileSortDirection::Desc => "FILE_SORT_DIRECTION_DESC",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "FILE_SORT_DIRECTION_UNSPECIFIED" => Some(Self::Unspecified),
            "FILE_SORT_DIRECTION_ASC" => Some(Self::Asc),
            "FILE_SORT_DIRECTION_DESC" => Some(Self::Desc),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
