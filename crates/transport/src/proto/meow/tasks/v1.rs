// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceTask {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub task_id: ::prost::alloc::string::String,
    #[prost(enumeration = "EvidenceTaskKind", tag = "3")]
    pub kind: i32,
    #[prost(enumeration = "EvidenceTaskState", tag = "4")]
    pub state: i32,
    #[prost(message, optional, tag = "5")]
    pub input: ::core::option::Option<super::input::v1::TaskInputIdentity>,
    #[prost(uint64, tag = "6")]
    pub bytes_processed: u64,
    #[prost(uint64, tag = "7")]
    pub total_bytes: u64,
    #[prost(message, optional, tag = "8")]
    pub result: ::core::option::Option<super::result::v1::EvidenceTaskResult>,
    #[prost(string, optional, tag = "9")]
    pub error_code: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceTaskResponse {
    #[prost(oneof = "evidence_task_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<evidence_task_response::Result>,
}
/// Nested message and enum types in `EvidenceTaskResponse`.
pub mod evidence_task_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::EvidenceTask),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum EvidenceTaskKind {
    Unspecified = 0,
    CarvePng = 1,
    CarveZip = 2,
    Digest = 3,
    NestedImport = 4,
    ContentIndex = 5,
    RegistrySearch = 6,
}
impl EvidenceTaskKind {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            EvidenceTaskKind::Unspecified => "EVIDENCE_TASK_KIND_UNSPECIFIED",
            EvidenceTaskKind::CarvePng => "EVIDENCE_TASK_KIND_CARVE_PNG",
            EvidenceTaskKind::CarveZip => "EVIDENCE_TASK_KIND_CARVE_ZIP",
            EvidenceTaskKind::Digest => "EVIDENCE_TASK_KIND_DIGEST",
            EvidenceTaskKind::NestedImport => "EVIDENCE_TASK_KIND_NESTED_IMPORT",
            EvidenceTaskKind::ContentIndex => "EVIDENCE_TASK_KIND_CONTENT_INDEX",
            EvidenceTaskKind::RegistrySearch => "EVIDENCE_TASK_KIND_REGISTRY_SEARCH",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "EVIDENCE_TASK_KIND_UNSPECIFIED" => Some(Self::Unspecified),
            "EVIDENCE_TASK_KIND_CARVE_PNG" => Some(Self::CarvePng),
            "EVIDENCE_TASK_KIND_CARVE_ZIP" => Some(Self::CarveZip),
            "EVIDENCE_TASK_KIND_DIGEST" => Some(Self::Digest),
            "EVIDENCE_TASK_KIND_NESTED_IMPORT" => Some(Self::NestedImport),
            "EVIDENCE_TASK_KIND_CONTENT_INDEX" => Some(Self::ContentIndex),
            "EVIDENCE_TASK_KIND_REGISTRY_SEARCH" => Some(Self::RegistrySearch),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum EvidenceTaskState {
    Unspecified = 0,
    Queued = 1,
    Running = 2,
    Cancelling = 3,
    Completed = 4,
    Failed = 5,
    Cancelled = 6,
}
impl EvidenceTaskState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            EvidenceTaskState::Unspecified => "EVIDENCE_TASK_STATE_UNSPECIFIED",
            EvidenceTaskState::Queued => "EVIDENCE_TASK_STATE_QUEUED",
            EvidenceTaskState::Running => "EVIDENCE_TASK_STATE_RUNNING",
            EvidenceTaskState::Cancelling => "EVIDENCE_TASK_STATE_CANCELLING",
            EvidenceTaskState::Completed => "EVIDENCE_TASK_STATE_COMPLETED",
            EvidenceTaskState::Failed => "EVIDENCE_TASK_STATE_FAILED",
            EvidenceTaskState::Cancelled => "EVIDENCE_TASK_STATE_CANCELLED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "EVIDENCE_TASK_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "EVIDENCE_TASK_STATE_QUEUED" => Some(Self::Queued),
            "EVIDENCE_TASK_STATE_RUNNING" => Some(Self::Running),
            "EVIDENCE_TASK_STATE_CANCELLING" => Some(Self::Cancelling),
            "EVIDENCE_TASK_STATE_COMPLETED" => Some(Self::Completed),
            "EVIDENCE_TASK_STATE_FAILED" => Some(Self::Failed),
            "EVIDENCE_TASK_STATE_CANCELLED" => Some(Self::Cancelled),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
