// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunReference {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(enumeration = "RunState", tag = "4")]
    pub state: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub run_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunScope {
    #[prost(oneof = "run_scope::Scope", tags = "1, 2")]
    pub scope: ::core::option::Option<run_scope::Scope>,
}
/// Nested message and enum types in `RunScope`.
pub mod run_scope {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Scope {
        #[prost(message, tag = "1")]
        Run(super::EntireRun),
        #[prost(message, tag = "2")]
        Targets(super::TargetScope),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EntireRun {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TargetScope {
    #[prost(string, repeated, tag = "1")]
    pub target_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CancelRunRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub scope: ::core::option::Option<RunScope>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RetryRunRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub scope: ::core::option::Option<RunScope>,
    #[prost(string, tag = "4")]
    pub client_request_key: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunReferenceResponse {
    #[prost(oneof = "run_reference_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<run_reference_response::Result>,
}
/// Nested message and enum types in `RunReferenceResponse`.
pub mod run_reference_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::RunReference),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum RunState {
    Unspecified = 0,
    Queued = 1,
    Running = 2,
    Succeeded = 3,
    Partial = 4,
    Failed = 5,
    Cancelled = 6,
    Interrupted = 7,
}
impl RunState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            RunState::Unspecified => "RUN_STATE_UNSPECIFIED",
            RunState::Queued => "RUN_STATE_QUEUED",
            RunState::Running => "RUN_STATE_RUNNING",
            RunState::Succeeded => "RUN_STATE_SUCCEEDED",
            RunState::Partial => "RUN_STATE_PARTIAL",
            RunState::Failed => "RUN_STATE_FAILED",
            RunState::Cancelled => "RUN_STATE_CANCELLED",
            RunState::Interrupted => "RUN_STATE_INTERRUPTED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "RUN_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "RUN_STATE_QUEUED" => Some(Self::Queued),
            "RUN_STATE_RUNNING" => Some(Self::Running),
            "RUN_STATE_SUCCEEDED" => Some(Self::Succeeded),
            "RUN_STATE_PARTIAL" => Some(Self::Partial),
            "RUN_STATE_FAILED" => Some(Self::Failed),
            "RUN_STATE_CANCELLED" => Some(Self::Cancelled),
            "RUN_STATE_INTERRUPTED" => Some(Self::Interrupted),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ActivityState {
    Unspecified = 0,
    Pending = 1,
    Ready = 2,
    Admitted = 3,
    Running = 4,
    Succeeded = 5,
    Failed = 6,
    Blocked = 7,
    Cancelled = 8,
}
impl ActivityState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ActivityState::Unspecified => "ACTIVITY_STATE_UNSPECIFIED",
            ActivityState::Pending => "ACTIVITY_STATE_PENDING",
            ActivityState::Ready => "ACTIVITY_STATE_READY",
            ActivityState::Admitted => "ACTIVITY_STATE_ADMITTED",
            ActivityState::Running => "ACTIVITY_STATE_RUNNING",
            ActivityState::Succeeded => "ACTIVITY_STATE_SUCCEEDED",
            ActivityState::Failed => "ACTIVITY_STATE_FAILED",
            ActivityState::Blocked => "ACTIVITY_STATE_BLOCKED",
            ActivityState::Cancelled => "ACTIVITY_STATE_CANCELLED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "ACTIVITY_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "ACTIVITY_STATE_PENDING" => Some(Self::Pending),
            "ACTIVITY_STATE_READY" => Some(Self::Ready),
            "ACTIVITY_STATE_ADMITTED" => Some(Self::Admitted),
            "ACTIVITY_STATE_RUNNING" => Some(Self::Running),
            "ACTIVITY_STATE_SUCCEEDED" => Some(Self::Succeeded),
            "ACTIVITY_STATE_FAILED" => Some(Self::Failed),
            "ACTIVITY_STATE_BLOCKED" => Some(Self::Blocked),
            "ACTIVITY_STATE_CANCELLED" => Some(Self::Cancelled),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum TargetStatus {
    Unspecified = 0,
    Verified = 1,
    Partial = 2,
    NeedsEvidence = 3,
    UnsupportedFeature = 4,
    CorruptMetadata = 5,
    Conflicted = 6,
    Failed = 7,
    Cancelled = 8,
}
impl TargetStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            TargetStatus::Unspecified => "TARGET_STATUS_UNSPECIFIED",
            TargetStatus::Verified => "TARGET_STATUS_VERIFIED",
            TargetStatus::Partial => "TARGET_STATUS_PARTIAL",
            TargetStatus::NeedsEvidence => "TARGET_STATUS_NEEDS_EVIDENCE",
            TargetStatus::UnsupportedFeature => "TARGET_STATUS_UNSUPPORTED_FEATURE",
            TargetStatus::CorruptMetadata => "TARGET_STATUS_CORRUPT_METADATA",
            TargetStatus::Conflicted => "TARGET_STATUS_CONFLICTED",
            TargetStatus::Failed => "TARGET_STATUS_FAILED",
            TargetStatus::Cancelled => "TARGET_STATUS_CANCELLED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "TARGET_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "TARGET_STATUS_VERIFIED" => Some(Self::Verified),
            "TARGET_STATUS_PARTIAL" => Some(Self::Partial),
            "TARGET_STATUS_NEEDS_EVIDENCE" => Some(Self::NeedsEvidence),
            "TARGET_STATUS_UNSUPPORTED_FEATURE" => Some(Self::UnsupportedFeature),
            "TARGET_STATUS_CORRUPT_METADATA" => Some(Self::CorruptMetadata),
            "TARGET_STATUS_CONFLICTED" => Some(Self::Conflicted),
            "TARGET_STATUS_FAILED" => Some(Self::Failed),
            "TARGET_STATUS_CANCELLED" => Some(Self::Cancelled),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
