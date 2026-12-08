//! Source capability requests submitted to the persisted structure runtime.

use domain::CaseId;
use source_kernel::task_runtime::{TaskManager, TaskRegistrationError};
use std::{path::Path, sync::Arc};
use structure_runtime::structure_import_service::NativeProcessingSelection;

mod cancellation;
mod lifecycle;
mod progress;
mod queue;
mod rebuild;
mod result;
mod search_recovery;
mod submission;
mod waiting;
pub(crate) use lifecycle::ProcessingRunLifecycle;

pub use import_core::application_events::ApplicationEventSink;
pub use rebuild::rebuild_timeline;
pub use search_recovery::enqueue_invalid as rebuild_invalid_search_indexes;

pub const CAPABILITY_TASK_GROUP_PREFIX: &str = "structure-processing|";

#[derive(Clone)]
pub struct PostImportRuntime {
    pub tasks: Arc<TaskManager>,
    pub capabilities: Arc<crate::structure_run_capabilities::StructureRunCapabilityPort>,
    pub events: Option<Arc<dyn ApplicationEventSink>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutableCapability {
    Timeline,
    Artifacts,
    Search,
}

impl ExecutableCapability {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Timeline => "timeline",
            Self::Artifacts => "artifacts",
            Self::Search => "search",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "timeline" => Some(Self::Timeline),
            "artifacts" => Some(Self::Artifacts),
            "search" => Some(Self::Search),
            _ => None,
        }
    }
    fn selection(self) -> NativeProcessingSelection {
        match self {
            Self::Timeline => NativeProcessingSelection::Timeline,
            Self::Artifacts => NativeProcessingSelection::Artifacts,
            Self::Search => NativeProcessingSelection::Search,
        }
    }
}

#[derive(PartialEq, Eq)]
pub enum RetryOutcome {
    Accepted,
    AlreadyActive,
    Full,
}

#[derive(Debug, thiserror::Error)]
pub enum PostImportError {
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Storage(#[from] source_kernel::storage_runtime::StorageRuntimeError),
    #[error(transparent)]
    Event(#[from] std::io::Error),
    #[error(transparent)]
    Registration(#[from] TaskRegistrationError),
    #[error(transparent)]
    Submission(#[from] structure_runtime::structure_import_service::StructureImportError),
    #[error(transparent)]
    RunStorage(#[from] persistence_sqlite::repositories::structure_run_repo::RunRepoError),
    #[error(transparent)]
    Control(#[from] persistence_sqlite::repositories::structure_run_control_repo::RunControlError),
    #[error(transparent)]
    RunControl(#[from] structure_runtime::structure_run_control_service::StructureRunControlError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Receipt(
        #[from] persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptError,
    ),
    #[error(transparent)]
    ProcessingOutput(#[from] persistence_source::analysis_results::AnalysisResultError),
    #[error(transparent)]
    CaseProjection(#[from] crate::case_projection_service::CaseProjectionScheduleError),
    #[error(transparent)]
    Search(#[from] crate::search_service::SearchError),
    #[error("source processing cancelled")]
    Cancelled,
    #[error("source processing is already active")]
    AlreadyActive,
    #[error("source processing queue is full")]
    QueueFull,
    #[error("source processing did not complete")]
    ExecutionFailed,
    #[error("source processing was interrupted")]
    Interrupted,
}

impl domain::error::ServiceErrorCategory for PostImportError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::RunControl(error) => error.category(),
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
            Self::AlreadyActive | Self::QueueFull => domain::error::ErrorCategory::Validation,
            Self::Database(_) | Self::Storage(_) | Self::Event(_) => {
                domain::error::ErrorCategory::Io
            }
            _ => domain::error::ErrorCategory::Internal,
        }
    }
}

pub fn enqueue_case_pending(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
) -> Result<usize, PostImportError> {
    queue::pending(runtime, case, root)
}

pub fn retry_capability(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
) -> Result<RetryOutcome, PostImportError> {
    queue::retry(runtime, case, root, source, kind)
}

pub fn cancel_capability(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
) -> Result<bool, PostImportError> {
    cancellation::cancel(runtime, case, root, source, kind)
}
