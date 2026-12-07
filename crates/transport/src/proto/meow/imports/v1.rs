// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ImportDataSourceRequest {
    #[prost(string, tag = "1")]
    pub client_request_key: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(enumeration = "SourceKind", tag = "3")]
    pub source_kind: i32,
    #[prost(enumeration = "TargetPlatform", tag = "4")]
    pub platform: i32,
    #[prost(string, optional, tag = "5")]
    pub profile: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ImportDataSourceResponse {
    #[prost(oneof = "import_data_source_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<import_data_source_response::Result>,
}
/// Nested message and enum types in `ImportDataSourceResponse`.
pub mod import_data_source_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::super::super::structure::v1::RunReference),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CancelImportRequest {
    #[prost(string, tag = "1")]
    pub job_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CancelImportResult {
    #[prost(bool, tag = "1")]
    pub requested: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CancelImportResponse {
    #[prost(oneof = "cancel_import_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<cancel_import_response::Result>,
}
/// Nested message and enum types in `CancelImportResponse`.
pub mod cancel_import_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::CancelImportResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LocalDisk {
    #[prost(uint32, tag = "1")]
    pub disk_number: u32,
    #[prost(string, tag = "2")]
    pub path: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub size: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LocalDisks {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<LocalDisk>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListLocalDisksRequest {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListLocalDisksResponse {
    #[prost(oneof = "list_local_disks_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<list_local_disks_response::Result>,
}
/// Nested message and enum types in `ListLocalDisksResponse`.
pub mod list_local_disks_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LocalDisks),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum SourceKind {
    Unspecified = 0,
    Auto = 1,
    LinuxEvidenceSet = 2,
    LocalDisk = 3,
}
impl SourceKind {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            SourceKind::Unspecified => "SOURCE_KIND_UNSPECIFIED",
            SourceKind::Auto => "SOURCE_KIND_AUTO",
            SourceKind::LinuxEvidenceSet => "SOURCE_KIND_LINUX_EVIDENCE_SET",
            SourceKind::LocalDisk => "SOURCE_KIND_LOCAL_DISK",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "SOURCE_KIND_UNSPECIFIED" => Some(Self::Unspecified),
            "SOURCE_KIND_AUTO" => Some(Self::Auto),
            "SOURCE_KIND_LINUX_EVIDENCE_SET" => Some(Self::LinuxEvidenceSet),
            "SOURCE_KIND_LOCAL_DISK" => Some(Self::LocalDisk),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum TargetPlatform {
    Unspecified = 0,
    Windows = 1,
    Linux = 2,
    Android = 3,
}
impl TargetPlatform {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            TargetPlatform::Unspecified => "TARGET_PLATFORM_UNSPECIFIED",
            TargetPlatform::Windows => "TARGET_PLATFORM_WINDOWS",
            TargetPlatform::Linux => "TARGET_PLATFORM_LINUX",
            TargetPlatform::Android => "TARGET_PLATFORM_ANDROID",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "TARGET_PLATFORM_UNSPECIFIED" => Some(Self::Unspecified),
            "TARGET_PLATFORM_WINDOWS" => Some(Self::Windows),
            "TARGET_PLATFORM_LINUX" => Some(Self::Linux),
            "TARGET_PLATFORM_ANDROID" => Some(Self::Android),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
