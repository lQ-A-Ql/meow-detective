use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const TOPIC_CASE_OPENED: &str = "case-opened";
pub const TOPIC_CASE_CLOSED: &str = "case-closed";
pub const TOPIC_JOB_CREATED: &str = "job-created";
pub const TOPIC_JOB_STARTED: &str = "job-started";
pub const TOPIC_JOB_PROGRESS: &str = "job-progress";
pub const TOPIC_JOB_COMPLETED: &str = "job-completed";
pub const TOPIC_JOB_FAILED: &str = "job-failed";
pub const TOPIC_JOB_CANCELLED: &str = "job-cancelled";
pub const TOPIC_DATA_SOURCE_IMPORTED: &str = "data-source-imported";
pub const TOPIC_ARTIFACT_ADDED: &str = "artifact-added";
pub const TOPIC_TIMELINE_UPDATED: &str = "timeline-updated";
pub const TOPIC_SEARCH_INDEX_PROGRESS: &str = "search-index-progress";
pub const TOPIC_PARTITION_PROGRESS: &str = "partition-progress";
pub const TOPIC_IMPORT_PHASE_PROGRESS: &str = "import-phase-progress";
pub const TOPIC_IMPORT_PARTIAL_RESULT: &str = "import-partial-result";
pub const TOPIC_JOB_CANCELLATION: &str = "job-cancellation";
pub const TOPIC_CACHE_INDEX_STATUS: &str = "cache-index-status";
pub const TOPIC_PERFORMANCE_REPORT_READY: &str = "performance-report-ready";
pub const TOPIC_ANALYSIS_EXTRACTION_PROGRESS: &str = "analysis-extraction-progress";
pub const TOPIC_FILE_EXTRACT_PROGRESS: &str = "file-extract-progress";
pub const TOPIC_CAPABILITY_STATUS_CHANGED: &str = "capability-status-changed";
pub const TOPIC_CAPABILITY_PROGRESS: &str = "capability-progress";
pub const TOPIC_STRUCTURE_RUN_CHANGED: &str = "structure-run-changed";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventTopic {
    CaseOpened,
    CaseClosed,
    JobCreated,
    JobStarted,
    JobProgress,
    JobCompleted,
    JobFailed,
    JobCancelled,
    DataSourceImported,
    ArtifactAdded,
    TimelineUpdated,
    #[serde(rename = "search-index-progress")]
    SearchIndexProgress,
    PartitionProgress,
    #[serde(rename = "import-phase-progress")]
    ImportPhaseProgress,
    #[serde(rename = "import-partial-result")]
    ImportPartialResult,
    #[serde(rename = "job-cancellation")]
    JobCancellation,
    #[serde(rename = "cache-index-status")]
    CacheIndexStatus,
    #[serde(rename = "performance-report-ready")]
    PerformanceReportReady,
    #[serde(rename = "analysis-extraction-progress")]
    AnalysisExtractionProgress,
    #[serde(rename = "file-extract-progress")]
    FileExtractProgress,
    CapabilityStatusChanged,
    CapabilityProgress,
    StructureRunChanged,
}

impl EventTopic {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CaseOpened => TOPIC_CASE_OPENED,
            Self::CaseClosed => TOPIC_CASE_CLOSED,
            Self::JobCreated => TOPIC_JOB_CREATED,
            Self::JobStarted => TOPIC_JOB_STARTED,
            Self::JobProgress => TOPIC_JOB_PROGRESS,
            Self::JobCompleted => TOPIC_JOB_COMPLETED,
            Self::JobFailed => TOPIC_JOB_FAILED,
            Self::JobCancelled => TOPIC_JOB_CANCELLED,
            Self::DataSourceImported => TOPIC_DATA_SOURCE_IMPORTED,
            Self::ArtifactAdded => TOPIC_ARTIFACT_ADDED,
            Self::TimelineUpdated => TOPIC_TIMELINE_UPDATED,
            Self::SearchIndexProgress => TOPIC_SEARCH_INDEX_PROGRESS,
            Self::PartitionProgress => TOPIC_PARTITION_PROGRESS,
            Self::ImportPhaseProgress => TOPIC_IMPORT_PHASE_PROGRESS,
            Self::ImportPartialResult => TOPIC_IMPORT_PARTIAL_RESULT,
            Self::JobCancellation => TOPIC_JOB_CANCELLATION,
            Self::CacheIndexStatus => TOPIC_CACHE_INDEX_STATUS,
            Self::PerformanceReportReady => TOPIC_PERFORMANCE_REPORT_READY,
            Self::AnalysisExtractionProgress => TOPIC_ANALYSIS_EXTRACTION_PROGRESS,
            Self::FileExtractProgress => TOPIC_FILE_EXTRACT_PROGRESS,
            Self::CapabilityStatusChanged => TOPIC_CAPABILITY_STATUS_CHANGED,
            Self::CapabilityProgress => TOPIC_CAPABILITY_PROGRESS,
            Self::StructureRunChanged => TOPIC_STRUCTURE_RUN_CHANGED,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventEnvelope<T> {
    pub event_id: String,
    pub topic: EventTopic,
    pub ts: DateTime<Utc>,
    pub payload: T,
}

#[cfg(test)]
#[path = "../../tests/unit/events.rs"]
mod tests;
