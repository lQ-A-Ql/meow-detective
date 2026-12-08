/// Typed error for notebook service operations.
#[derive(Debug, thiserror::Error)]
pub enum NotebookError {
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(&'static str),
    #[error("notebook query changed; refresh the first page")]
    StaleCursor,
    #[error("notebook object belongs to another case")]
    WrongCase,
    #[error("citation evidence version changed")]
    EvidenceChanged,
    #[error(transparent)]
    File(#[from] evidence_access::file_service::FileServiceError),
    #[error(transparent)]
    Artifact(#[from] crate::artifact_service::ArtifactServiceError),
    #[error(transparent)]
    Timeline(#[from] crate::timeline_service::TimelineServiceError),
    #[error(transparent)]
    Graph(#[from] crate::graph_service::GraphServiceError),
    #[error("{0}")]
    Other(String),
}

impl From<import_core::step_recorder::StepRecorderError> for NotebookError {
    fn from(error: import_core::step_recorder::StepRecorderError) -> Self {
        match error {
            import_core::step_recorder::StepRecorderError::Db(error) => Self::Db(error),
        }
    }
}

impl domain::error::ServiceErrorCategory for NotebookError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Db(persistence_sqlite::DbError::SourceRevisionChanged) => {
                domain::error::ErrorCategory::Validation
            }
            Self::Db(_) | Self::Sqlite(_) => domain::error::ErrorCategory::Io,
            Self::NotFound(_)
            | Self::Invalid(_)
            | Self::StaleCursor
            | Self::WrongCase
            | Self::EvidenceChanged => domain::error::ErrorCategory::Validation,
            Self::File(error) => domain::error::ServiceErrorCategory::category(error),
            Self::Artifact(error) => domain::error::ServiceErrorCategory::category(error),
            Self::Timeline(error) => domain::error::ServiceErrorCategory::category(error),
            Self::Graph(error) => domain::error::ServiceErrorCategory::category(error),
            Self::Other(_) => domain::error::ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::Db(persistence_sqlite::DbError::SourceRevisionChanged) => {
                Some("EVIDENCE_BINDING_CHANGED")
            }
            Self::StaleCursor => Some("NOTEBOOK_CURSOR_CHANGED"),
            Self::WrongCase => Some("NOTEBOOK_CASE_CHANGED"),
            Self::EvidenceChanged => Some("EVIDENCE_BINDING_CHANGED"),
            Self::File(error) => domain::error::ServiceErrorCategory::code(error),
            Self::Artifact(error) => domain::error::ServiceErrorCategory::code(error),
            Self::Timeline(error) => domain::error::ServiceErrorCategory::code(error),
            Self::Graph(error) => domain::error::ServiceErrorCategory::code(error),
            _ => None,
        }
    }
}
