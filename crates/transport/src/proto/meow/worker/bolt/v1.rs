// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadOptions {
    #[prost(bytes = "vec", repeated, tag = "1")]
    pub prefix: ::prost::alloc::vec::Vec<::prost::alloc::vec::Vec<u8>>,
    #[prost(bytes = "vec", repeated, tag = "2")]
    pub record_keys: ::prost::alloc::vec::Vec<::prost::alloc::vec::Vec<u8>>,
    #[prost(bytes = "vec", repeated, tag = "3")]
    pub value_keys: ::prost::alloc::vec::Vec<::prost::alloc::vec::Vec<u8>>,
    #[prost(uint32, optional, tag = "4")]
    pub parent_depth: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    pub bucket_parent_depth: ::core::option::Option<u32>,
    #[prost(bytes = "vec", repeated, tag = "6")]
    pub parent_suffix: ::prost::alloc::vec::Vec<::prost::alloc::vec::Vec<u8>>,
    #[prost(bool, tag = "7")]
    pub include_buckets: bool,
    #[prost(uint64, tag = "8")]
    pub max_file_bytes: u64,
    #[prost(uint32, tag = "9")]
    pub max_entries: u32,
    #[prost(uint32, tag = "10")]
    pub max_depth: u32,
    #[prost(uint64, tag = "11")]
    pub max_output_bytes: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ResourceLimits {
    #[prost(uint64, tag = "1")]
    pub memory_limit_bytes: u64,
    #[prost(uint64, tag = "2")]
    pub max_runtime_millis: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadRequest {
    #[prost(enumeration = "ProtocolVersion", tag = "1")]
    pub protocol_version: i32,
    #[prost(string, tag = "2")]
    pub request_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub input_path: ::prost::alloc::string::String,
    #[prost(uint64, tag = "4")]
    pub input_size: u64,
    #[prost(bytes = "vec", tag = "5")]
    pub input_sha256: ::prost::alloc::vec::Vec<u8>,
    #[prost(message, optional, tag = "6")]
    pub options: ::core::option::Option<ReadOptions>,
    #[prost(message, optional, tag = "7")]
    pub limits: ::core::option::Option<ResourceLimits>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadMetadata {
    #[prost(uint32, tag = "1")]
    pub page_size: u32,
    #[prost(uint64, tag = "2")]
    pub txid: u64,
    #[prost(bool, tag = "3")]
    pub metadata_checksum_verified: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadEntry {
    #[prost(bytes = "vec", repeated, tag = "1")]
    pub bucket_path: ::prost::alloc::vec::Vec<::prost::alloc::vec::Vec<u8>>,
    #[prost(bytes = "vec", tag = "2")]
    pub key: ::prost::alloc::vec::Vec<u8>,
    #[prost(uint64, optional, tag = "3")]
    pub value_length: ::core::option::Option<u64>,
    #[prost(bytes = "vec", optional, tag = "4")]
    pub value: ::core::option::Option<::prost::alloc::vec::Vec<u8>>,
    #[prost(bool, tag = "5")]
    pub is_bucket: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadReport {
    #[prost(message, optional, tag = "1")]
    pub metadata: ::core::option::Option<ReadMetadata>,
    #[prost(message, repeated, tag = "2")]
    pub entries: ::prost::alloc::vec::Vec<ReadEntry>,
    #[prost(uint64, tag = "3")]
    pub visited_entries: u64,
    #[prost(uint64, tag = "4")]
    pub visited_buckets: u64,
    #[prost(uint32, optional, tag = "5")]
    pub missing_bucket: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct VerifiedRead {
    #[prost(bytes = "vec", tag = "1")]
    pub input_sha256: ::prost::alloc::vec::Vec<u8>,
    #[prost(message, optional, tag = "2")]
    pub report: ::core::option::Option<ReadReport>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadFailure {
    #[prost(enumeration = "ReadFailureCode", tag = "1")]
    pub code: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadResponse {
    #[prost(enumeration = "ProtocolVersion", tag = "1")]
    pub protocol_version: i32,
    #[prost(string, tag = "2")]
    pub request_id: ::prost::alloc::string::String,
    #[prost(oneof = "read_response::Result", tags = "3, 4")]
    pub result: ::core::option::Option<read_response::Result>,
}
/// Nested message and enum types in `ReadResponse`.
pub mod read_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "3")]
        Complete(super::VerifiedRead),
        #[prost(message, tag = "4")]
        Failed(super::ReadFailure),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ProtocolVersion {
    Unspecified = 0,
    V1 = 1,
}
impl ProtocolVersion {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ProtocolVersion::Unspecified => "PROTOCOL_VERSION_UNSPECIFIED",
            ProtocolVersion::V1 => "PROTOCOL_VERSION_V1",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "PROTOCOL_VERSION_UNSPECIFIED" => Some(Self::Unspecified),
            "PROTOCOL_VERSION_V1" => Some(Self::V1),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ReadFailureCode {
    Unspecified = 0,
    InputChanged = 1,
    Io = 2,
    InvalidOptions = 3,
    InputLimit = 4,
    EntryLimit = 5,
    DepthLimit = 6,
    OutputLimit = 7,
    Decode = 8,
}
impl ReadFailureCode {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ReadFailureCode::Unspecified => "READ_FAILURE_CODE_UNSPECIFIED",
            ReadFailureCode::InputChanged => "READ_FAILURE_CODE_INPUT_CHANGED",
            ReadFailureCode::Io => "READ_FAILURE_CODE_IO",
            ReadFailureCode::InvalidOptions => "READ_FAILURE_CODE_INVALID_OPTIONS",
            ReadFailureCode::InputLimit => "READ_FAILURE_CODE_INPUT_LIMIT",
            ReadFailureCode::EntryLimit => "READ_FAILURE_CODE_ENTRY_LIMIT",
            ReadFailureCode::DepthLimit => "READ_FAILURE_CODE_DEPTH_LIMIT",
            ReadFailureCode::OutputLimit => "READ_FAILURE_CODE_OUTPUT_LIMIT",
            ReadFailureCode::Decode => "READ_FAILURE_CODE_DECODE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "READ_FAILURE_CODE_UNSPECIFIED" => Some(Self::Unspecified),
            "READ_FAILURE_CODE_INPUT_CHANGED" => Some(Self::InputChanged),
            "READ_FAILURE_CODE_IO" => Some(Self::Io),
            "READ_FAILURE_CODE_INVALID_OPTIONS" => Some(Self::InvalidOptions),
            "READ_FAILURE_CODE_INPUT_LIMIT" => Some(Self::InputLimit),
            "READ_FAILURE_CODE_ENTRY_LIMIT" => Some(Self::EntryLimit),
            "READ_FAILURE_CODE_DEPTH_LIMIT" => Some(Self::DepthLimit),
            "READ_FAILURE_CODE_OUTPUT_LIMIT" => Some(Self::OutputLimit),
            "READ_FAILURE_CODE_DECODE" => Some(Self::Decode),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
