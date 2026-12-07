// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct OpenFileHandleRequest {
    #[prost(message, optional, tag = "2")]
    pub expected_session_binding:
        ::core::option::Option<super::super::evidence::v1::EvidenceBinding>,
    #[prost(message, optional, tag = "3")]
    pub file_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileHandle {
    #[prost(string, tag = "1")]
    pub handle_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub size: u64,
    #[prost(string, optional, tag = "3")]
    pub mime: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(enumeration = "FilePreviewKind", optional, tag = "4")]
    pub preview_kind: ::core::option::Option<i32>,
    #[prost(message, optional, tag = "5")]
    pub binding: ::core::option::Option<super::super::evidence::v1::EvidenceBinding>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct OpenFileHandleResponse {
    #[prost(oneof = "open_file_handle_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<open_file_handle_response::Result>,
}
/// Nested message and enum types in `OpenFileHandleResponse`.
pub mod open_file_handle_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::FileHandle),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadFileRangeRequest {
    #[prost(string, tag = "1")]
    pub handle_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub offset: u64,
    #[prost(uint32, tag = "3")]
    pub length: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileRange {
    #[prost(uint64, tag = "1")]
    pub offset: u64,
    #[prost(bytes = "vec", tag = "2")]
    pub data: ::prost::alloc::vec::Vec<u8>,
    #[prost(bool, tag = "3")]
    pub eof: bool,
    #[prost(message, optional, tag = "4")]
    pub source_revision: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadFileRangeResponse {
    #[prost(oneof = "read_file_range_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<read_file_range_response::Result>,
}
/// Nested message and enum types in `ReadFileRangeResponse`.
pub mod read_file_range_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::FileRange),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CloseFileHandleRequest {
    #[prost(string, tag = "1")]
    pub handle_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CloseFileHandleResult {
    #[prost(bool, tag = "1")]
    pub closed: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CloseFileHandleResponse {
    #[prost(oneof = "close_file_handle_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<close_file_handle_response::Result>,
}
/// Nested message and enum types in `CloseFileHandleResponse`.
pub mod close_file_handle_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::CloseFileHandleResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum FilePreviewKind {
    Unspecified = 0,
    Image = 1,
    Video = 2,
    Audio = 3,
    Document = 4,
    ImageMetadataOnly = 5,
}
impl FilePreviewKind {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            FilePreviewKind::Unspecified => "FILE_PREVIEW_KIND_UNSPECIFIED",
            FilePreviewKind::Image => "FILE_PREVIEW_KIND_IMAGE",
            FilePreviewKind::Video => "FILE_PREVIEW_KIND_VIDEO",
            FilePreviewKind::Audio => "FILE_PREVIEW_KIND_AUDIO",
            FilePreviewKind::Document => "FILE_PREVIEW_KIND_DOCUMENT",
            FilePreviewKind::ImageMetadataOnly => "FILE_PREVIEW_KIND_IMAGE_METADATA_ONLY",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "FILE_PREVIEW_KIND_UNSPECIFIED" => Some(Self::Unspecified),
            "FILE_PREVIEW_KIND_IMAGE" => Some(Self::Image),
            "FILE_PREVIEW_KIND_VIDEO" => Some(Self::Video),
            "FILE_PREVIEW_KIND_AUDIO" => Some(Self::Audio),
            "FILE_PREVIEW_KIND_DOCUMENT" => Some(Self::Document),
            "FILE_PREVIEW_KIND_IMAGE_METADATA_ONLY" => Some(Self::ImageMetadataOnly),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
