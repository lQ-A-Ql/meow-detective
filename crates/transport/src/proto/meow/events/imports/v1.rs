// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ImportPhaseMetrics {
    #[prost(uint64, optional, tag = "1")]
    pub elapsed_ms: ::core::option::Option<u64>,
    #[prost(uint64, tag = "2")]
    pub rss_mb: u64,
    #[prost(uint32, tag = "3")]
    pub workers: u32,
    #[prost(uint64, tag = "4")]
    pub rows_processed: u64,
    #[prost(uint64, optional, tag = "5")]
    pub rows_total: ::core::option::Option<u64>,
    #[prost(double, optional, tag = "6")]
    pub rows_per_sec: ::core::option::Option<f64>,
    #[prost(uint64, tag = "7")]
    pub bytes_processed: u64,
    #[prost(uint64, optional, tag = "8")]
    pub bytes_total: ::core::option::Option<u64>,
    #[prost(double, optional, tag = "9")]
    pub mb_per_sec: ::core::option::Option<f64>,
    #[prost(uint32, tag = "10")]
    pub warnings: u32,
    #[prost(uint32, tag = "11")]
    pub skipped: u32,
    #[prost(uint32, tag = "12")]
    pub failed: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PartialResult {
    #[prost(enumeration = "PartialResultKind", tag = "1")]
    pub kind: i32,
    #[prost(string, tag = "2")]
    pub scope_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub ready_count: u64,
    #[prost(uint64, optional, tag = "4")]
    pub total_estimate: ::core::option::Option<u64>,
    #[prost(string, tag = "5")]
    pub query_key: ::prost::alloc::string::String,
    #[prost(enumeration = "ResultFreshness", tag = "6")]
    pub freshness: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ImportPhaseProgress {
    #[prost(string, tag = "1")]
    pub job_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub data_source_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(enumeration = "ImportPhase", tag = "4")]
    pub phase: i32,
    #[prost(enumeration = "ImportPhaseState", tag = "5")]
    pub state: i32,
    #[prost(uint32, tag = "6")]
    pub percent: u32,
    #[prost(string, tag = "7")]
    pub detail: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "8")]
    pub metrics: ::core::option::Option<ImportPhaseMetrics>,
    #[prost(message, repeated, tag = "9")]
    pub partial_results: ::prost::alloc::vec::Vec<PartialResult>,
    #[prost(bool, tag = "10")]
    pub cancellable: bool,
    #[prost(bool, tag = "11")]
    pub cancel_requested: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct JobCancellation {
    #[prost(string, tag = "1")]
    pub job_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub requested_at: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub acknowledged_at: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(enumeration = "CancellationState", tag = "4")]
    pub state: i32,
    #[prost(bool, tag = "5")]
    pub safe_to_close: bool,
    #[prost(string, tag = "6")]
    pub detail: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct IndexCacheStatus {
    #[prost(string, tag = "1")]
    pub cache_key: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub state: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub indexed_count: u64,
    #[prost(uint64, optional, tag = "4")]
    pub total_count: ::core::option::Option<u64>,
    #[prost(string, tag = "5")]
    pub updated_at: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "6")]
    pub message: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PerformanceReportSummary {
    #[prost(string, tag = "1")]
    pub report_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub job_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "3")]
    pub generated_at: ::prost::alloc::string::String,
    #[prost(uint64, tag = "4")]
    pub elapsed_ms: u64,
    #[prost(uint64, optional, tag = "5")]
    pub peak_memory_bytes: ::core::option::Option<u64>,
    #[prost(string, tag = "6")]
    pub summary: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PerformanceMetric {
    #[prost(string, tag = "1")]
    pub key: ::prost::alloc::string::String,
    #[prost(double, tag = "2")]
    pub value: f64,
    #[prost(string, tag = "3")]
    pub unit: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PerformanceReport {
    #[prost(message, optional, tag = "1")]
    pub summary: ::core::option::Option<PerformanceReportSummary>,
    #[prost(message, repeated, tag = "2")]
    pub metrics: ::prost::alloc::vec::Vec<PerformanceMetric>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ImportPhase {
    Unspecified = 0,
    Queued = 1,
    Attach = 2,
    Probe = 3,
    Enumerate = 4,
    MergeEnumeration = 5,
    Analyze = 6,
    MergeAnalysis = 7,
    HashEvidence = 8,
    BuildIndexes = 9,
    Timeline = 10,
    Checkpoint = 11,
    PostReady = 12,
    Finalize = 13,
}
impl ImportPhase {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ImportPhase::Unspecified => "IMPORT_PHASE_UNSPECIFIED",
            ImportPhase::Queued => "IMPORT_PHASE_QUEUED",
            ImportPhase::Attach => "IMPORT_PHASE_ATTACH",
            ImportPhase::Probe => "IMPORT_PHASE_PROBE",
            ImportPhase::Enumerate => "IMPORT_PHASE_ENUMERATE",
            ImportPhase::MergeEnumeration => "IMPORT_PHASE_MERGE_ENUMERATION",
            ImportPhase::Analyze => "IMPORT_PHASE_ANALYZE",
            ImportPhase::MergeAnalysis => "IMPORT_PHASE_MERGE_ANALYSIS",
            ImportPhase::HashEvidence => "IMPORT_PHASE_HASH_EVIDENCE",
            ImportPhase::BuildIndexes => "IMPORT_PHASE_BUILD_INDEXES",
            ImportPhase::Timeline => "IMPORT_PHASE_TIMELINE",
            ImportPhase::Checkpoint => "IMPORT_PHASE_CHECKPOINT",
            ImportPhase::PostReady => "IMPORT_PHASE_POST_READY",
            ImportPhase::Finalize => "IMPORT_PHASE_FINALIZE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "IMPORT_PHASE_UNSPECIFIED" => Some(Self::Unspecified),
            "IMPORT_PHASE_QUEUED" => Some(Self::Queued),
            "IMPORT_PHASE_ATTACH" => Some(Self::Attach),
            "IMPORT_PHASE_PROBE" => Some(Self::Probe),
            "IMPORT_PHASE_ENUMERATE" => Some(Self::Enumerate),
            "IMPORT_PHASE_MERGE_ENUMERATION" => Some(Self::MergeEnumeration),
            "IMPORT_PHASE_ANALYZE" => Some(Self::Analyze),
            "IMPORT_PHASE_MERGE_ANALYSIS" => Some(Self::MergeAnalysis),
            "IMPORT_PHASE_HASH_EVIDENCE" => Some(Self::HashEvidence),
            "IMPORT_PHASE_BUILD_INDEXES" => Some(Self::BuildIndexes),
            "IMPORT_PHASE_TIMELINE" => Some(Self::Timeline),
            "IMPORT_PHASE_CHECKPOINT" => Some(Self::Checkpoint),
            "IMPORT_PHASE_POST_READY" => Some(Self::PostReady),
            "IMPORT_PHASE_FINALIZE" => Some(Self::Finalize),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ImportPhaseState {
    Unspecified = 0,
    Pending = 1,
    Running = 2,
    Completed = 3,
    Skipped = 4,
    Cancelling = 5,
    Cancelled = 6,
    Failed = 7,
    Partial = 8,
}
impl ImportPhaseState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ImportPhaseState::Unspecified => "IMPORT_PHASE_STATE_UNSPECIFIED",
            ImportPhaseState::Pending => "IMPORT_PHASE_STATE_PENDING",
            ImportPhaseState::Running => "IMPORT_PHASE_STATE_RUNNING",
            ImportPhaseState::Completed => "IMPORT_PHASE_STATE_COMPLETED",
            ImportPhaseState::Skipped => "IMPORT_PHASE_STATE_SKIPPED",
            ImportPhaseState::Cancelling => "IMPORT_PHASE_STATE_CANCELLING",
            ImportPhaseState::Cancelled => "IMPORT_PHASE_STATE_CANCELLED",
            ImportPhaseState::Failed => "IMPORT_PHASE_STATE_FAILED",
            ImportPhaseState::Partial => "IMPORT_PHASE_STATE_PARTIAL",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "IMPORT_PHASE_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "IMPORT_PHASE_STATE_PENDING" => Some(Self::Pending),
            "IMPORT_PHASE_STATE_RUNNING" => Some(Self::Running),
            "IMPORT_PHASE_STATE_COMPLETED" => Some(Self::Completed),
            "IMPORT_PHASE_STATE_SKIPPED" => Some(Self::Skipped),
            "IMPORT_PHASE_STATE_CANCELLING" => Some(Self::Cancelling),
            "IMPORT_PHASE_STATE_CANCELLED" => Some(Self::Cancelled),
            "IMPORT_PHASE_STATE_FAILED" => Some(Self::Failed),
            "IMPORT_PHASE_STATE_PARTIAL" => Some(Self::Partial),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum PartialResultKind {
    Unspecified = 0,
    FileTree = 1,
    FileRows = 2,
    Partition = 3,
    TimelineEvents = 4,
    TimelineBuckets = 5,
    ArtifactFamily = 6,
    SearchIndex = 7,
    EvidenceHash = 8,
}
impl PartialResultKind {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            PartialResultKind::Unspecified => "PARTIAL_RESULT_KIND_UNSPECIFIED",
            PartialResultKind::FileTree => "PARTIAL_RESULT_KIND_FILE_TREE",
            PartialResultKind::FileRows => "PARTIAL_RESULT_KIND_FILE_ROWS",
            PartialResultKind::Partition => "PARTIAL_RESULT_KIND_PARTITION",
            PartialResultKind::TimelineEvents => "PARTIAL_RESULT_KIND_TIMELINE_EVENTS",
            PartialResultKind::TimelineBuckets => "PARTIAL_RESULT_KIND_TIMELINE_BUCKETS",
            PartialResultKind::ArtifactFamily => "PARTIAL_RESULT_KIND_ARTIFACT_FAMILY",
            PartialResultKind::SearchIndex => "PARTIAL_RESULT_KIND_SEARCH_INDEX",
            PartialResultKind::EvidenceHash => "PARTIAL_RESULT_KIND_EVIDENCE_HASH",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "PARTIAL_RESULT_KIND_UNSPECIFIED" => Some(Self::Unspecified),
            "PARTIAL_RESULT_KIND_FILE_TREE" => Some(Self::FileTree),
            "PARTIAL_RESULT_KIND_FILE_ROWS" => Some(Self::FileRows),
            "PARTIAL_RESULT_KIND_PARTITION" => Some(Self::Partition),
            "PARTIAL_RESULT_KIND_TIMELINE_EVENTS" => Some(Self::TimelineEvents),
            "PARTIAL_RESULT_KIND_TIMELINE_BUCKETS" => Some(Self::TimelineBuckets),
            "PARTIAL_RESULT_KIND_ARTIFACT_FAMILY" => Some(Self::ArtifactFamily),
            "PARTIAL_RESULT_KIND_SEARCH_INDEX" => Some(Self::SearchIndex),
            "PARTIAL_RESULT_KIND_EVIDENCE_HASH" => Some(Self::EvidenceHash),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ResultFreshness {
    Unspecified = 0,
    Ready = 1,
    Partial = 2,
    Deferred = 3,
    Stale = 4,
    Invalidated = 5,
}
impl ResultFreshness {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ResultFreshness::Unspecified => "RESULT_FRESHNESS_UNSPECIFIED",
            ResultFreshness::Ready => "RESULT_FRESHNESS_READY",
            ResultFreshness::Partial => "RESULT_FRESHNESS_PARTIAL",
            ResultFreshness::Deferred => "RESULT_FRESHNESS_DEFERRED",
            ResultFreshness::Stale => "RESULT_FRESHNESS_STALE",
            ResultFreshness::Invalidated => "RESULT_FRESHNESS_INVALIDATED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "RESULT_FRESHNESS_UNSPECIFIED" => Some(Self::Unspecified),
            "RESULT_FRESHNESS_READY" => Some(Self::Ready),
            "RESULT_FRESHNESS_PARTIAL" => Some(Self::Partial),
            "RESULT_FRESHNESS_DEFERRED" => Some(Self::Deferred),
            "RESULT_FRESHNESS_STALE" => Some(Self::Stale),
            "RESULT_FRESHNESS_INVALIDATED" => Some(Self::Invalidated),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum CancellationState {
    Unspecified = 0,
    NotRequested = 1,
    Requested = 2,
    Acknowledged = 3,
    Draining = 4,
    Cancelled = 5,
    TimedOut = 6,
}
impl CancellationState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            CancellationState::Unspecified => "CANCELLATION_STATE_UNSPECIFIED",
            CancellationState::NotRequested => "CANCELLATION_STATE_NOT_REQUESTED",
            CancellationState::Requested => "CANCELLATION_STATE_REQUESTED",
            CancellationState::Acknowledged => "CANCELLATION_STATE_ACKNOWLEDGED",
            CancellationState::Draining => "CANCELLATION_STATE_DRAINING",
            CancellationState::Cancelled => "CANCELLATION_STATE_CANCELLED",
            CancellationState::TimedOut => "CANCELLATION_STATE_TIMED_OUT",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "CANCELLATION_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "CANCELLATION_STATE_NOT_REQUESTED" => Some(Self::NotRequested),
            "CANCELLATION_STATE_REQUESTED" => Some(Self::Requested),
            "CANCELLATION_STATE_ACKNOWLEDGED" => Some(Self::Acknowledged),
            "CANCELLATION_STATE_DRAINING" => Some(Self::Draining),
            "CANCELLATION_STATE_CANCELLED" => Some(Self::Cancelled),
            "CANCELLATION_STATE_TIMED_OUT" => Some(Self::TimedOut),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
