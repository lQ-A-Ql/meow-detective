#[derive(Debug, thiserror::Error)]
pub enum TargetControlError {
    #[error(transparent)]
    Persistence(
        #[from] persistence_sqlite::repositories::structure_run_control_repo::RunControlError,
    ),
    #[error(transparent)]
    Runtime(#[from] super::super::RuntimeError),
    #[error("target control requires the original validated request")]
    InvalidRequest,
    #[error("target control does not recognize target {0}")]
    UnknownTarget(String),
    #[error("target control does not recognize activity {0}")]
    UnknownActivity(String),
    #[error("target control producer identity is inconsistent")]
    ProducerConflict,
    #[error("target control consumer relation exceeds the run work limit")]
    Capacity,
    #[error("target {0} has no retryable result or activity")]
    NotRetryable(String),
    #[error("retry has no selected retryable targets")]
    EmptyRetry,
    #[error("target control activity scope differs from the request")]
    ScopeMismatch,
    #[error("a cancelled activity cannot acquire new consumers in the same attempt")]
    CancelledWorkReused,
}

impl From<TargetControlError> for super::super::RuntimeError {
    fn from(error: TargetControlError) -> Self {
        use persistence_sqlite::repositories::structure_run_control_repo::RunControlError;
        match error {
            TargetControlError::Runtime(error) => error,
            TargetControlError::Persistence(RunControlError::LostOwner) => Self::LostOwner,
            TargetControlError::Persistence(RunControlError::Database(error)) => {
                Self::Database(error)
            }
            TargetControlError::Persistence(RunControlError::Run(error)) => Self::RunStorage(error),
            error => Self::Io(std::io::Error::other(error)),
        }
    }
}
