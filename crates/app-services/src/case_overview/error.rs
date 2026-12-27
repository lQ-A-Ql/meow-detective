use crate::artifact_service::ArtifactServiceError;
use domain::error::{ErrorCategory, ServiceErrorCategory};

#[derive(Debug, thiserror::Error)]
pub enum CaseOverviewError {
    #[error(transparent)]
    Artifact(#[from] ArtifactServiceError),
    #[error("{0}")]
    Other(String),
}

impl ServiceErrorCategory for CaseOverviewError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::Artifact(error) => error.category(),
            Self::Other(_) => ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::Artifact(error) => error.code(),
            Self::Other(_) => None,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        match self {
            Self::Artifact(error) => error.recoverable(),
            Self::Other(_) => None,
        }
    }
}
