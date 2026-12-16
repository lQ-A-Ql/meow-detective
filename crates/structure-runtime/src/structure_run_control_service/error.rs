use domain::error::{ErrorCategory, ServiceErrorCategory};
use persistence_sqlite::repositories::RunControlError;
use persistence_sqlite::repositories::RunRepoError;
use source_kernel::task_runtime::TaskRegistrationError;

#[derive(Debug, thiserror::Error)]
pub enum StructureRunControlError {
    #[error(transparent)]
    Recovery(#[from] domain::structure::RunRecoveryFailure),
    #[error("structure run control parameters are invalid")]
    InvalidRequest,
    #[error("structure run is unavailable in the active case")]
    Unavailable,
    #[error("structure run control session is unavailable")]
    SessionUnavailable,
    #[error("structure run has no owned original job")]
    JobBinding,
    #[error("import group admission timed out")]
    ImportAdmissionTimeout,
    #[error("structure run worker must drain before retry")]
    WorkerActive,
    #[error("structure run worker is unavailable; recovery is required")]
    WorkerUnavailable,
    #[error("structure cancellation is still draining")]
    CancellationPending,
    #[error("structure run was cancelled while waiting for admission")]
    Cancelled,
    #[error("structure run background execution was interrupted")]
    BackgroundFailure,
    #[error(transparent)]
    Control(#[from] RunControlError),
    #[error(transparent)]
    Run(#[from] RunRepoError),
    #[error(transparent)]
    Execution(Box<crate::structure_run_service::StructureRunServiceError>),
    #[error(transparent)]
    Query(#[from] crate::structure_run_query_service::StructureRunQueryError),
    #[error(transparent)]
    Event(#[from] crate::structure_run_event_service::StructureRunEventError),
    #[error(transparent)]
    Import(Box<crate::structure_import_service::StructureImportError>),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Task(#[from] TaskRegistrationError),
    #[error(transparent)]
    Lifecycle(#[from] std::io::Error),
}

impl From<crate::structure_run_service::StructureRunServiceError> for StructureRunControlError {
    fn from(error: crate::structure_run_service::StructureRunServiceError) -> Self {
        Self::Execution(Box::new(error))
    }
}

impl From<crate::structure_import_service::StructureImportError> for StructureRunControlError {
    fn from(error: crate::structure_import_service::StructureImportError) -> Self {
        Self::Import(Box::new(error))
    }
}

impl ServiceErrorCategory for StructureRunControlError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidRequest
            | Self::WorkerActive
            | Self::Control(
                RunControlError::InvalidScope
                | RunControlError::UnknownTarget
                | RunControlError::TargetComplete
                | RunControlError::Conflict
                | RunControlError::NotRetryable
                | RunControlError::Limit,
            ) => ErrorCategory::Validation,
            Self::Unavailable | Self::Control(RunControlError::LostOwner) => {
                ErrorCategory::Security
            }
            Self::CancellationPending | Self::ImportAdmissionTimeout => ErrorCategory::Timeout,
            Self::Cancelled => ErrorCategory::Cancelled,
            Self::Recovery(_) => ErrorCategory::Validation,
            Self::Execution(error) => error.category(),
            Self::Query(error) => error.category(),
            Self::Import(error) => error.category(),
            _ => ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::Execution(error) => error.code(),
            Self::Recovery(failure) => Some(failure.code.as_str()),
            _ => Some("STRUCTURE_RUN_CONTROL"),
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        if let Self::Execution(error) = self {
            return error.user_message();
        }
        if let Self::Recovery(failure) = self {
            return Some(failure.message());
        }
        Some(match self {
            Self::InvalidRequest => "The structure run control parameters are invalid",
            Self::Unavailable => "The structure run is unavailable in the active case",
            Self::WorkerActive => "Wait for the current attempt to finish before retrying",
            Self::WorkerUnavailable => "Recover the interrupted structure run before continuing",
            Self::CancellationPending => "Structure cancellation is still completing",
            _ => "The structure run control operation could not be completed",
        })
    }
}
