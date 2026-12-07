// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct VolumeRequest {
    #[prost(message, optional, tag = "1")]
    pub source_revision: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
    #[prost(uint32, tag = "2")]
    pub partition_index: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CredentialRequest {
    #[prost(message, optional, tag = "1")]
    pub source_revision: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
    #[prost(uint32, tag = "2")]
    pub partition_index: u32,
    #[prost(string, tag = "3")]
    pub credential: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MemoryUnlockRequest {
    #[prost(message, optional, tag = "1")]
    pub source_revision: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
    #[prost(uint32, tag = "2")]
    pub partition_index: u32,
    #[prost(string, tag = "3")]
    pub memory_image_path: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Protector {
    #[prost(uint32, tag = "1")]
    pub code: u32,
    #[prost(string, tag = "2")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub label: ::prost::alloc::string::String,
    #[prost(bool, tag = "4")]
    pub unlockable: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RecoveryPasswordReconstruction {
    #[prost(string, tag = "1")]
    pub status: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub password: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub volume_guid: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub protector_guid: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub reverse_datum_fingerprint: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub reason: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct VolumeStatus {
    #[prost(message, optional, tag = "16")]
    pub binding: ::core::option::Option<super::super::evidence::v1::EvidenceBinding>,
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "2")]
    pub partition_index: u32,
    #[prost(bool, tag = "3")]
    pub unlocked: bool,
    #[prost(string, tag = "4")]
    pub encryption_method: ::prost::alloc::string::String,
    #[prost(uint32, tag = "5")]
    pub encryption_method_code: u32,
    #[prost(bool, tag = "6")]
    pub decryptable: bool,
    #[prost(uint32, tag = "7")]
    pub bytes_per_sector: u32,
    #[prost(string, tag = "8")]
    pub metadata_fingerprint: ::prost::alloc::string::String,
    #[prost(uint32, tag = "9")]
    pub metadata_copy_count: u32,
    #[prost(message, repeated, tag = "10")]
    pub protectors: ::prost::alloc::vec::Vec<Protector>,
    #[prost(bool, tag = "11")]
    pub supports_password: bool,
    #[prost(bool, tag = "12")]
    pub supports_recovery_password: bool,
    #[prost(bool, tag = "13")]
    pub stored_key_available: bool,
    #[prost(string, optional, tag = "14")]
    pub plaintext_filesystem: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "15")]
    pub recovery_password_reconstruction: ::core::option::Option<RecoveryPasswordReconstruction>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CatalogImport {
    #[prost(message, optional, tag = "1")]
    pub volume: ::core::option::Option<VolumeStatus>,
    #[prost(bool, tag = "2")]
    pub imported: bool,
    #[prost(uint64, optional, tag = "3")]
    pub file_count: ::core::option::Option<u64>,
    #[prost(uint64, optional, tag = "4")]
    pub directory_count: ::core::option::Option<u64>,
    #[prost(uint64, optional, tag = "5")]
    pub total_size: ::core::option::Option<u64>,
    #[prost(string, repeated, tag = "6")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct VolumeResponse {
    #[prost(oneof = "volume_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<volume_response::Result>,
}
/// Nested message and enum types in `VolumeResponse`.
pub mod volume_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::VolumeStatus),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CatalogImportResponse {
    #[prost(oneof = "catalog_import_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<catalog_import_response::Result>,
}
/// Nested message and enum types in `CatalogImportResponse`.
pub mod catalog_import_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::CatalogImport),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DictionaryStartRequest {
    #[prost(message, optional, tag = "1")]
    pub source_revision: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
    #[prost(uint32, tag = "2")]
    pub partition_index: u32,
    #[prost(enumeration = "DictionaryBackend", tag = "3")]
    pub backend: i32,
    #[prost(string, tag = "4")]
    pub dictionary_path: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DictionaryTaskRequest {
    #[prost(string, tag = "1")]
    pub task_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub source_revision: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DictionaryAttack {
    #[prost(message, optional, tag = "8")]
    pub binding: ::core::option::Option<super::super::evidence::v1::EvidenceBinding>,
    #[prost(uint32, tag = "9")]
    pub partition_index: u32,
    #[prost(string, tag = "1")]
    pub task_id: ::prost::alloc::string::String,
    #[prost(enumeration = "DictionaryPhase", tag = "2")]
    pub phase: i32,
    #[prost(enumeration = "DictionaryBackend", tag = "3")]
    pub backend: i32,
    #[prost(uint64, tag = "4")]
    pub tested_candidates: u64,
    #[prost(uint64, tag = "5")]
    pub bytes_processed: u64,
    #[prost(uint64, tag = "6")]
    pub total_bytes: u64,
    #[prost(string, optional, tag = "7")]
    pub error: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DictionaryResponse {
    #[prost(oneof = "dictionary_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<dictionary_response::Result>,
}
/// Nested message and enum types in `DictionaryResponse`.
pub mod dictionary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::DictionaryAttack),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DictionaryOptional {
    #[prost(message, optional, tag = "1")]
    pub value: ::core::option::Option<DictionaryAttack>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DictionaryOptionalResponse {
    #[prost(oneof = "dictionary_optional_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<dictionary_optional_response::Result>,
}
/// Nested message and enum types in `DictionaryOptionalResponse`.
pub mod dictionary_optional_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::DictionaryOptional),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DictionaryCancelResult {
    #[prost(bool, tag = "1")]
    pub cancelled: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DictionaryCancelResponse {
    #[prost(oneof = "dictionary_cancel_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<dictionary_cancel_response::Result>,
}
/// Nested message and enum types in `DictionaryCancelResponse`.
pub mod dictionary_cancel_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::DictionaryCancelResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EmptyResult {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EmptyResponse {
    #[prost(oneof = "empty_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<empty_response::Result>,
}
/// Nested message and enum types in `EmptyResponse`.
pub mod empty_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::EmptyResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum DictionaryBackend {
    Unspecified = 0,
    Cpu = 1,
    Gpu = 2,
}
impl DictionaryBackend {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            DictionaryBackend::Unspecified => "DICTIONARY_BACKEND_UNSPECIFIED",
            DictionaryBackend::Cpu => "DICTIONARY_BACKEND_CPU",
            DictionaryBackend::Gpu => "DICTIONARY_BACKEND_GPU",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "DICTIONARY_BACKEND_UNSPECIFIED" => Some(Self::Unspecified),
            "DICTIONARY_BACKEND_CPU" => Some(Self::Cpu),
            "DICTIONARY_BACKEND_GPU" => Some(Self::Gpu),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum DictionaryPhase {
    Unspecified = 0,
    Queued = 1,
    Running = 2,
    Cancelling = 3,
    Found = 4,
    Exhausted = 5,
    Cancelled = 6,
    Failed = 7,
}
impl DictionaryPhase {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            DictionaryPhase::Unspecified => "DICTIONARY_PHASE_UNSPECIFIED",
            DictionaryPhase::Queued => "DICTIONARY_PHASE_QUEUED",
            DictionaryPhase::Running => "DICTIONARY_PHASE_RUNNING",
            DictionaryPhase::Cancelling => "DICTIONARY_PHASE_CANCELLING",
            DictionaryPhase::Found => "DICTIONARY_PHASE_FOUND",
            DictionaryPhase::Exhausted => "DICTIONARY_PHASE_EXHAUSTED",
            DictionaryPhase::Cancelled => "DICTIONARY_PHASE_CANCELLED",
            DictionaryPhase::Failed => "DICTIONARY_PHASE_FAILED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "DICTIONARY_PHASE_UNSPECIFIED" => Some(Self::Unspecified),
            "DICTIONARY_PHASE_QUEUED" => Some(Self::Queued),
            "DICTIONARY_PHASE_RUNNING" => Some(Self::Running),
            "DICTIONARY_PHASE_CANCELLING" => Some(Self::Cancelling),
            "DICTIONARY_PHASE_FOUND" => Some(Self::Found),
            "DICTIONARY_PHASE_EXHAUSTED" => Some(Self::Exhausted),
            "DICTIONARY_PHASE_CANCELLED" => Some(Self::Cancelled),
            "DICTIONARY_PHASE_FAILED" => Some(Self::Failed),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
