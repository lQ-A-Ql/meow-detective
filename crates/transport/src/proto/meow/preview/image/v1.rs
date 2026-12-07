// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MetadataWarning {
    #[prost(string, tag = "1")]
    pub code: ::prost::alloc::string::String,
    #[prost(enumeration = "IssueSeverity", tag = "2")]
    pub severity: i32,
    #[prost(string, tag = "3")]
    pub message: ::prost::alloc::string::String,
    #[prost(uint64, optional, tag = "4")]
    pub offset: ::core::option::Option<u64>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExifBlock {
    #[prost(string, tag = "1")]
    pub source: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub offset: u64,
    #[prost(uint64, tag = "3")]
    pub length: u64,
    #[prost(bool, tag = "4")]
    pub decoded: bool,
    #[prost(uint32, tag = "5")]
    pub field_count: u32,
    #[prost(message, repeated, tag = "6")]
    pub warnings: ::prost::alloc::vec::Vec<MetadataWarning>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Segment {
    #[prost(string, tag = "1")]
    pub kind: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub offset: u64,
    #[prost(uint64, tag = "3")]
    pub length: u64,
    #[prost(string, optional, tag = "4")]
    pub detail: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StructureFinding {
    #[prost(string, tag = "1")]
    pub code: ::prost::alloc::string::String,
    #[prost(enumeration = "IssueSeverity", tag = "2")]
    pub severity: i32,
    #[prost(uint64, optional, tag = "3")]
    pub offset: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "4")]
    pub detail: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StructureHashes {
    #[prost(string, optional, tag = "1")]
    pub whole_file_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub trailing_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "3")]
    pub trailing_hashed_bytes: ::core::option::Option<u64>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ImageStructure {
    #[prost(uint64, optional, tag = "1")]
    pub declared_end: ::core::option::Option<u64>,
    #[prost(uint64, optional, tag = "2")]
    pub trailing_bytes: ::core::option::Option<u64>,
    #[prost(bool, tag = "3")]
    pub truncated: bool,
    #[prost(uint32, tag = "4")]
    pub segment_count: u32,
    #[prost(message, repeated, tag = "5")]
    pub segments: ::prost::alloc::vec::Vec<Segment>,
    #[prost(bool, tag = "6")]
    pub segments_truncated: bool,
    #[prost(message, repeated, tag = "7")]
    pub findings: ::prost::alloc::vec::Vec<StructureFinding>,
    #[prost(message, optional, tag = "8")]
    pub hashes: ::core::option::Option<StructureHashes>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ImageMetadata {
    #[prost(enumeration = "MetadataStatus", tag = "1")]
    pub status: i32,
    #[prost(string, optional, tag = "2")]
    pub format: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "3")]
    pub width: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    pub height: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    pub orientation: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "6")]
    pub make: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "7")]
    pub model: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub software: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub date_time_original: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub create_date: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "11")]
    pub modify_date: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "12")]
    pub lens_model: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(double, optional, tag = "13")]
    pub latitude: ::core::option::Option<f64>,
    #[prost(double, optional, tag = "14")]
    pub longitude: ::core::option::Option<f64>,
    #[prost(double, optional, tag = "15")]
    pub altitude: ::core::option::Option<f64>,
    #[prost(string, optional, tag = "16")]
    pub gps_date_time: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "17")]
    pub warnings: ::prost::alloc::vec::Vec<MetadataWarning>,
    #[prost(message, repeated, tag = "18")]
    pub exif_blocks: ::prost::alloc::vec::Vec<ExifBlock>,
    #[prost(message, optional, tag = "19")]
    pub structure: ::core::option::Option<ImageStructure>,
    #[prost(message, optional, tag = "20")]
    pub binding: ::core::option::Option<super::super::super::evidence::v1::EvidenceBinding>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ImageMetadataResponse {
    #[prost(oneof = "image_metadata_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<image_metadata_response::Result>,
}
/// Nested message and enum types in `ImageMetadataResponse`.
pub mod image_metadata_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ImageMetadata),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum MetadataStatus {
    Unspecified = 0,
    Present = 1,
    Absent = 2,
    Unsupported = 3,
    Corrupt = 4,
    Oversized = 5,
}
impl MetadataStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            MetadataStatus::Unspecified => "METADATA_STATUS_UNSPECIFIED",
            MetadataStatus::Present => "METADATA_STATUS_PRESENT",
            MetadataStatus::Absent => "METADATA_STATUS_ABSENT",
            MetadataStatus::Unsupported => "METADATA_STATUS_UNSUPPORTED",
            MetadataStatus::Corrupt => "METADATA_STATUS_CORRUPT",
            MetadataStatus::Oversized => "METADATA_STATUS_OVERSIZED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "METADATA_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "METADATA_STATUS_PRESENT" => Some(Self::Present),
            "METADATA_STATUS_ABSENT" => Some(Self::Absent),
            "METADATA_STATUS_UNSUPPORTED" => Some(Self::Unsupported),
            "METADATA_STATUS_CORRUPT" => Some(Self::Corrupt),
            "METADATA_STATUS_OVERSIZED" => Some(Self::Oversized),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum IssueSeverity {
    Unspecified = 0,
    Info = 1,
    Warning = 2,
    Error = 3,
}
impl IssueSeverity {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            IssueSeverity::Unspecified => "ISSUE_SEVERITY_UNSPECIFIED",
            IssueSeverity::Info => "ISSUE_SEVERITY_INFO",
            IssueSeverity::Warning => "ISSUE_SEVERITY_WARNING",
            IssueSeverity::Error => "ISSUE_SEVERITY_ERROR",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "ISSUE_SEVERITY_UNSPECIFIED" => Some(Self::Unspecified),
            "ISSUE_SEVERITY_INFO" => Some(Self::Info),
            "ISSUE_SEVERITY_WARNING" => Some(Self::Warning),
            "ISSUE_SEVERITY_ERROR" => Some(Self::Error),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
