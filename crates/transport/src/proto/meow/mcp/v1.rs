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
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BrowseRegistryKeyRequest {
    #[prost(message, optional, tag = "1")]
    pub file_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
    #[prost(string, tag = "2")]
    pub key_path: ::prost::alloc::string::String,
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
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetHostStatusRequest {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListHostToolsRequest {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HostSettings {
    #[prost(bool, tag = "1")]
    pub enabled: bool,
    #[prost(string, repeated, tag = "2")]
    pub disabled_tools: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "3")]
    pub policy_version: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SetHostSettingsRequest {
    #[prost(message, optional, tag = "1")]
    pub settings: ::core::option::Option<HostSettings>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HostStatus {
    #[prost(message, optional, tag = "1")]
    pub settings: ::core::option::Option<HostSettings>,
    #[prost(bool, tag = "2")]
    pub running: bool,
    #[prost(string, optional, tag = "3")]
    pub endpoint: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub last_error: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HostStatusResponse {
    #[prost(oneof = "host_status_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<host_status_response::Result>,
}
/// Nested message and enum types in `HostStatusResponse`.
pub mod host_status_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::HostStatus),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HostTool {
    #[prost(string, tag = "1")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub description: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub input_schema: ::core::option::Option<super::super::common::v1::AttributeValue>,
    #[prost(message, optional, tag = "4")]
    pub output_schema: ::core::option::Option<super::super::common::v1::AttributeValue>,
    #[prost(bool, tag = "5")]
    pub read_only: bool,
    #[prost(bool, tag = "6")]
    pub destructive: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HostTools {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<HostTool>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListHostToolsResponse {
    #[prost(oneof = "list_host_tools_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<list_host_tools_response::Result>,
}
/// Nested message and enum types in `ListHostToolsResponse`.
pub mod list_host_tools_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::HostTools),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CallHostToolRequest {
    #[prost(string, tag = "1")]
    pub name: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub arguments: ::core::option::Option<super::super::common::v1::AttributeValue>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HostMetrics {
    #[prost(bool, tag = "1")]
    pub running: bool,
    #[prost(uint32, tag = "2")]
    pub active_requests: u32,
    #[prost(uint32, tag = "3")]
    pub queued_requests: u32,
    #[prost(uint64, tag = "4")]
    pub total_calls: u64,
    #[prost(uint64, tag = "5")]
    pub successful_calls: u64,
    #[prost(uint64, tag = "6")]
    pub failed_calls: u64,
    #[prost(uint64, tag = "7")]
    pub cancelled_calls: u64,
    #[prost(uint64, tag = "8")]
    pub total_duration_ms: u64,
    #[prost(uint64, tag = "9")]
    pub average_duration_ms: u64,
    #[prost(uint64, tag = "10")]
    pub current_rss_mb: u64,
    #[prost(uint64, tag = "11")]
    pub peak_rss_mb: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HostToolCallResult {
    #[prost(oneof = "host_tool_call_result::Outcome", tags = "1, 2, 3")]
    pub outcome: ::core::option::Option<host_tool_call_result::Outcome>,
}
/// Nested message and enum types in `HostToolCallResult`.
pub mod host_tool_call_result {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Outcome {
        #[prost(message, tag = "1")]
        Value(super::super::super::common::v1::AttributeValue),
        #[prost(message, tag = "2")]
        Metrics(super::HostMetrics),
        #[prost(message, tag = "3")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CallHostToolResponse {
    #[prost(oneof = "call_host_tool_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<call_host_tool_response::Result>,
}
/// Nested message and enum types in `CallHostToolResponse`.
pub mod call_host_tool_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::HostToolCallResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HostJobRequest {
    #[prost(string, tag = "1")]
    pub job_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HostTaskRequest {
    #[prost(string, tag = "1")]
    pub task_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StartContentIndexRequest {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub idempotency_key: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StartReportExportRequest {
    #[prost(string, tag = "1")]
    pub template_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub format: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub idempotency_key: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct HostListFilesRequest {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub parent_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "3")]
    pub offset: ::core::option::Option<u64>,
    #[prost(uint32, optional, tag = "4")]
    pub limit: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CancelHostJobResult {
    #[prost(string, tag = "1")]
    pub job_id: ::prost::alloc::string::String,
    #[prost(bool, tag = "2")]
    pub cancel_requested: bool,
    #[prost(string, tag = "3")]
    pub status: ::prost::alloc::string::String,
}
// @@protoc_insertion_point(module)
