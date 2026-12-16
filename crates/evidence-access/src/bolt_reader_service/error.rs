#[derive(Debug, thiserror::Error)]
pub enum BoltReadError {
    #[error("Bolt input exceeds the supported byte limit")]
    InputLimit,
    #[error("Bolt input changed before the worker read")]
    InputChanged,
    #[error("Bolt traversal exceeds its entry limit")]
    EntryLimit,
    #[error("Bolt traversal exceeds its depth limit")]
    DepthLimit,
    #[error("Bolt input path is invalid")]
    InvalidInput,
    #[error("Bolt reader runtime is unavailable")]
    MissingWorker,
    #[error("Bolt reading was cancelled")]
    Cancelled,
    #[error("Bolt reader exceeded its time limit")]
    Timeout,
    #[error("Bolt reader exceeded its output limit")]
    OutputLimit,
    #[error("Bolt reader process failed")]
    WorkerFailed,
    #[error("Bolt reader response is invalid")]
    InvalidResponse,
    #[error("Bolt input could not be decoded")]
    Decode,
    #[error("Bolt worker IO failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Bolt worker protocol failed")]
    Protocol(#[from] prost::DecodeError),
    #[error("{0}")]
    Budget(#[from] source_kernel::resources::ResourceError),
}

impl domain::error::ServiceErrorCategory for BoltReadError {
    fn recoverable(&self) -> Option<bool> {
        matches!(
            self,
            Self::Cancelled
                | Self::Timeout
                | Self::Budget(source_kernel::resources::ResourceError::Busy)
        )
        .then_some(true)
    }
    fn category(&self) -> domain::error::ErrorCategory {
        use domain::error::ErrorCategory;
        match self {
            Self::Cancelled => ErrorCategory::Cancelled,
            Self::Timeout => ErrorCategory::Timeout,
            Self::InputLimit | Self::OutputLimit | Self::EntryLimit | Self::DepthLimit => {
                ErrorCategory::Unsupported
            }
            Self::InvalidInput | Self::InputChanged => ErrorCategory::Validation,
            Self::MissingWorker | Self::WorkerFailed => ErrorCategory::External,
            Self::Decode => ErrorCategory::Parser,
            Self::InvalidResponse | Self::Protocol(_) => ErrorCategory::Internal,
            Self::Io(_) | Self::Budget(_) => ErrorCategory::Io,
        }
    }
}
