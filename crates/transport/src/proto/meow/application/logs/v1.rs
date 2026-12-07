// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LogFilter {
    #[prost(string, tag = "1")]
    pub text: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub target: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub job_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadLogsRequest {
    #[prost(enumeration = "LogDirection", tag = "1")]
    pub direction: i32,
    #[prost(string, repeated, tag = "2")]
    pub cursors: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "3")]
    pub filter: ::core::option::Option<LogFilter>,
    #[prost(uint32, tag = "4")]
    pub limit_per_level: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LogRecord {
    #[prost(string, tag = "1")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub sequence: u64,
    #[prost(string, tag = "3")]
    pub timestamp: ::prost::alloc::string::String,
    #[prost(enumeration = "LogLevel", tag = "4")]
    pub level: i32,
    #[prost(string, tag = "5")]
    pub target: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub message: ::prost::alloc::string::String,
    #[prost(map = "string, string", tag = "7")]
    pub fields:
        ::std::collections::HashMap<::prost::alloc::string::String, ::prost::alloc::string::String>,
    #[prost(string, tag = "8")]
    pub thread_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "9")]
    pub thread_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, tag = "10")]
    pub truncated: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LogPage {
    #[prost(enumeration = "LogLevel", tag = "1")]
    pub level: i32,
    #[prost(message, repeated, tag = "2")]
    pub records: ::prost::alloc::vec::Vec<LogRecord>,
    #[prost(string, tag = "3")]
    pub forward_cursor: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub backward_cursor: ::prost::alloc::string::String,
    #[prost(bool, tag = "5")]
    pub has_more: bool,
    #[prost(bool, tag = "6")]
    pub gap: bool,
    #[prost(uint64, tag = "7")]
    pub emitted: u64,
    #[prost(uint64, tag = "8")]
    pub evicted: u64,
    #[prost(uint64, tag = "9")]
    pub truncated: u64,
    #[prost(uint64, tag = "10")]
    pub file_dropped: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LogWriter {
    #[prost(string, optional, tag = "1")]
    pub failure: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, tag = "2")]
    pub failed_records: u64,
    #[prost(uint64, tag = "3")]
    pub queued_records: u64,
    #[prost(uint64, tag = "4")]
    pub queued_bytes: u64,
    #[prost(uint64, tag = "5")]
    pub written_sequence: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LogSnapshot {
    #[prost(string, tag = "1")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub upper_sequence: u64,
    #[prost(message, repeated, tag = "3")]
    pub pages: ::prost::alloc::vec::Vec<LogPage>,
    #[prost(message, optional, tag = "4")]
    pub writer: ::core::option::Option<LogWriter>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadLogsResponse {
    #[prost(oneof = "read_logs_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<read_logs_response::Result>,
}
/// Nested message and enum types in `ReadLogsResponse`.
pub mod read_logs_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LogSnapshot),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetLogRequest {
    #[prost(string, tag = "1")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub sequence: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetLogResponse {
    #[prost(oneof = "get_log_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_log_response::Result>,
}
/// Nested message and enum types in `GetLogResponse`.
pub mod get_log_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LogRecord),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReopenLogWriterRequest {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReopenLogWriterResponse {
    #[prost(oneof = "reopen_log_writer_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<reopen_log_writer_response::Result>,
}
/// Nested message and enum types in `ReopenLogWriterResponse`.
pub mod reopen_log_writer_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LogWriter),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum LogLevel {
    Unspecified = 0,
    Info = 1,
    Warning = 2,
    Error = 3,
}
impl LogLevel {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            LogLevel::Unspecified => "LOG_LEVEL_UNSPECIFIED",
            LogLevel::Info => "LOG_LEVEL_INFO",
            LogLevel::Warning => "LOG_LEVEL_WARNING",
            LogLevel::Error => "LOG_LEVEL_ERROR",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "LOG_LEVEL_UNSPECIFIED" => Some(Self::Unspecified),
            "LOG_LEVEL_INFO" => Some(Self::Info),
            "LOG_LEVEL_WARNING" => Some(Self::Warning),
            "LOG_LEVEL_ERROR" => Some(Self::Error),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum LogDirection {
    Unspecified = 0,
    Latest = 1,
    Forward = 2,
    Backward = 3,
}
impl LogDirection {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            LogDirection::Unspecified => "LOG_DIRECTION_UNSPECIFIED",
            LogDirection::Latest => "LOG_DIRECTION_LATEST",
            LogDirection::Forward => "LOG_DIRECTION_FORWARD",
            LogDirection::Backward => "LOG_DIRECTION_BACKWARD",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "LOG_DIRECTION_UNSPECIFIED" => Some(Self::Unspecified),
            "LOG_DIRECTION_LATEST" => Some(Self::Latest),
            "LOG_DIRECTION_FORWARD" => Some(Self::Forward),
            "LOG_DIRECTION_BACKWARD" => Some(Self::Backward),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
