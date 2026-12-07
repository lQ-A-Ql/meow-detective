// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct JobSnapshot {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub scope: ::prost::alloc::string::String,
    #[prost(uint32, tag = "4")]
    pub progress: u32,
    #[prost(enumeration = "JobStatus", tag = "5")]
    pub status: i32,
    #[prost(string, tag = "6")]
    pub detail: ::prost::alloc::string::String,
    #[prost(uint32, tag = "7")]
    pub warning_count: u32,
    #[prost(uint32, tag = "8")]
    pub skipped_count: u32,
    #[prost(uint32, tag = "9")]
    pub failed_count: u32,
    #[prost(bool, tag = "10")]
    pub partial: bool,
    #[prost(string, optional, tag = "11")]
    pub current_partition: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "12")]
    pub completed_partitions: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "13")]
    pub total_partitions: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "14")]
    pub partition_progress: ::core::option::Option<u32>,
    #[prost(message, optional, tag = "15")]
    pub structure_run: ::core::option::Option<super::super::structure::v1::RunReference>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct WarningItem {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub title: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub detail: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TraceItem {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub ts: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub message: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct JobActivity {
    #[prost(message, optional, tag = "1")]
    pub job: ::core::option::Option<JobSnapshot>,
    #[prost(message, optional, tag = "2")]
    pub warning: ::core::option::Option<WarningItem>,
    #[prost(message, optional, tag = "3")]
    pub trace: ::core::option::Option<TraceItem>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct JobsSnapshotRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct JobsSnapshot {
    #[prost(message, repeated, tag = "1")]
    pub entries: ::prost::alloc::vec::Vec<JobActivity>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct JobsSnapshotResponse {
    #[prost(oneof = "jobs_snapshot_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<jobs_snapshot_response::Result>,
}
/// Nested message and enum types in `JobsSnapshotResponse`.
pub mod jobs_snapshot_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::JobsSnapshot),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum JobStatus {
    Unspecified = 0,
    Pending = 1,
    Running = 2,
    Completed = 3,
    Failed = 4,
    Warning = 5,
    Cancelling = 6,
    Cancelled = 7,
}
impl JobStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            JobStatus::Unspecified => "JOB_STATUS_UNSPECIFIED",
            JobStatus::Pending => "JOB_STATUS_PENDING",
            JobStatus::Running => "JOB_STATUS_RUNNING",
            JobStatus::Completed => "JOB_STATUS_COMPLETED",
            JobStatus::Failed => "JOB_STATUS_FAILED",
            JobStatus::Warning => "JOB_STATUS_WARNING",
            JobStatus::Cancelling => "JOB_STATUS_CANCELLING",
            JobStatus::Cancelled => "JOB_STATUS_CANCELLED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "JOB_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "JOB_STATUS_PENDING" => Some(Self::Pending),
            "JOB_STATUS_RUNNING" => Some(Self::Running),
            "JOB_STATUS_COMPLETED" => Some(Self::Completed),
            "JOB_STATUS_FAILED" => Some(Self::Failed),
            "JOB_STATUS_WARNING" => Some(Self::Warning),
            "JOB_STATUS_CANCELLING" => Some(Self::Cancelling),
            "JOB_STATUS_CANCELLED" => Some(Self::Cancelled),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
