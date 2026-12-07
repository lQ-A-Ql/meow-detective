// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadFileRequest {
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(uint32, optional, tag = "4")]
    pub length: ::core::option::Option<u32>,
    #[prost(enumeration = "FileEncoding", optional, tag = "5")]
    pub encoding: ::core::option::Option<i32>,
    #[prost(message, optional, tag = "6")]
    pub expected_session_binding:
        ::core::option::Option<super::super::evidence::v1::EvidenceBinding>,
    #[prost(oneof = "read_file_request::Target", tags = "7, 2")]
    pub target: ::core::option::Option<read_file_request::Target>,
}
/// Nested message and enum types in `ReadFileRequest`.
pub mod read_file_request {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Target {
        #[prost(message, tag = "7")]
        FileRef(super::super::super::evidence::v1::EvidenceRef),
        #[prost(string, tag = "2")]
        HandleId(::prost::alloc::string::String),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileChunk {
    #[prost(string, tag = "1")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub handle_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub source_revision: ::core::option::Option<super::super::common::v1::SourceRevisionRef>,
    #[prost(uint64, tag = "4")]
    pub size: u64,
    #[prost(uint64, tag = "5")]
    pub offset: u64,
    #[prost(uint32, tag = "6")]
    pub bytes_read: u32,
    #[prost(uint64, tag = "7")]
    pub next_offset: u64,
    #[prost(bool, tag = "8")]
    pub eof: bool,
    #[prost(bytes = "vec", tag = "11")]
    pub chunk_sha256: ::prost::alloc::vec::Vec<u8>,
    #[prost(message, optional, tag = "12")]
    pub binding: ::core::option::Option<super::super::evidence::v1::EvidenceBinding>,
    #[prost(oneof = "file_chunk::Content", tags = "9, 10")]
    pub content: ::core::option::Option<file_chunk::Content>,
}
/// Nested message and enum types in `FileChunk`.
pub mod file_chunk {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Content {
        #[prost(string, tag = "9")]
        Text(::prost::alloc::string::String),
        #[prost(bytes, tag = "10")]
        Data(::prost::alloc::vec::Vec<u8>),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CloseFileRequest {
    #[prost(string, tag = "1")]
    pub handle_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CloseFileResponse {
    #[prost(bool, tag = "1")]
    pub closed: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExtractEvidenceFileRequest {
    #[prost(message, optional, tag = "1")]
    pub file_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
    #[prost(string, optional, tag = "2")]
    pub destination_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub relative_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, tag = "4")]
    pub overwrite: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum FileEncoding {
    Unspecified = 0,
    Auto = 1,
    Utf8 = 2,
    Base64 = 3,
}
impl FileEncoding {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            FileEncoding::Unspecified => "FILE_ENCODING_UNSPECIFIED",
            FileEncoding::Auto => "FILE_ENCODING_AUTO",
            FileEncoding::Utf8 => "FILE_ENCODING_UTF8",
            FileEncoding::Base64 => "FILE_ENCODING_BASE64",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "FILE_ENCODING_UNSPECIFIED" => Some(Self::Unspecified),
            "FILE_ENCODING_AUTO" => Some(Self::Auto),
            "FILE_ENCODING_UTF8" => Some(Self::Utf8),
            "FILE_ENCODING_BASE64" => Some(Self::Base64),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
