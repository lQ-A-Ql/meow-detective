//! Source capability requests submitted to the persisted structure runtime.

use domain::CaseId;
use source_kernel::task_runtime::{TaskManager, TaskRegistrationError};
use std::{path::Path, sync::Arc};
use structure_runtime::structure_import_service::NativeProcessingSelection;

mod cancellation;
mod progress;
mod queue;
mod rebuild;
mod result;
mod submission;
mod waiting;
mod worker;

pub use import_core::application_events::ApplicationEventSink;
pub use rebuild::rebuild_timeline;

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
}

impl ExecutableCapability {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Timeline => "timeline",
            Self::Artifacts => "artifacts",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "timeline" => Some(Self::Timeline),
            "artifacts" => Some(Self::Artifacts),
            _ => None,
        }
    }
    fn selection(self) -> NativeProcessingSelection {
        match self {
            Self::Timeline => NativeProcessingSelection::Timeline,
            Self::Artifacts => NativeProcessingSelection::Artifacts,
        }
    }
}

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
    Run(Box<structure_runtime::structure_run_service::StructureRunServiceError>),
    #[error(transparent)]
    RunStorage(#[from] persistence_sqlite::repositories::structure_run_repo::RunRepoError),
    #[error(transparent)]
    Control(#[from] persistence_sqlite::repositories::structure_run_control_repo::RunControlError),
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

impl From<structure_runtime::structure_run_service::StructureRunServiceError> for PostImportError {
    fn from(error: structure_runtime::structure_run_service::StructureRunServiceError) -> Self {
        Self::Run(Box::new(error))
    }
}

impl transport::ServiceErrorCategory for PostImportError {
    fn category(&self) -> transport::ErrorCategory {
        match self {
            Self::Cancelled => transport::ErrorCategory::Cancelled,
            Self::AlreadyActive | Self::QueueFull => transport::ErrorCategory::Validation,
            Self::Database(_) | Self::Storage(_) | Self::Event(_) => transport::ErrorCategory::Io,
            _ => transport::ErrorCategory::Internal,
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
