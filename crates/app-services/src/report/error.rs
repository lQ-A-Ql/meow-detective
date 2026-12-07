#[derive(Debug, thiserror::Error)]
pub enum ReportError {
    #[error("invalid report input: {0}")]
    InvalidInput(&'static str),
    #[error("confirmed analysis result is unavailable")]
    AnalysisUnavailable,
    #[error("selected analysis result has changed")]
    AnalysisChanged,
    #[error(transparent)]
    Analysis(#[from] persistence_source::analysis_results::AnalysisResultError),
    #[error(transparent)]
    Receipt(
        #[from] persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptError,
    ),
    #[error(transparent)]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Other(String),
    #[error("report export cancelled")]
    Cancelled,
    #[error(transparent)]
    File(#[from] evidence_access::file_service::FileServiceError),
    #[error(transparent)]
    Lineage(#[from] persistence_sqlite::repositories::evidence_lineage_repo::LineageRepoError),
    #[error(transparent)]
    LineageModel(#[from] domain::evidence_lineage::EvidenceLineageError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
}

impl transport::ServiceErrorCategory for ReportError {
    fn category(&self) -> transport::ErrorCategory {
        match self {
            Self::InvalidInput(_) | Self::AnalysisUnavailable | Self::AnalysisChanged => {
                transport::ErrorCategory::Validation
            }
            Self::Analysis(error) => match error {
                persistence_source::analysis_results::AnalysisResultError::SourceChanged
                | persistence_source::analysis_results::AnalysisResultError::DependencyMismatch
                | persistence_source::analysis_results::AnalysisResultError::GenerationMismatch
                | persistence_source::analysis_results::AnalysisResultError::Database(
                    persistence_sqlite::DbError::SourceRevisionChanged,
                ) => transport::ErrorCategory::Validation,
                persistence_source::analysis_results::AnalysisResultError::Io(_)
                | persistence_source::analysis_results::AnalysisResultError::Database(_) => {
                    transport::ErrorCategory::Io
                }
                _ => transport::ErrorCategory::Parser,
            },
            Self::Receipt(_) | Self::Json(_) => transport::ErrorCategory::Parser,
            Self::Storage(_) => transport::ErrorCategory::Io,
            Self::Db(error) => match error.category() {
                persistence_sqlite::connection::DbErrorCategory::Io => transport::ErrorCategory::Io,
                persistence_sqlite::connection::DbErrorCategory::Timeout => {
                    transport::ErrorCategory::Timeout
                }
                persistence_sqlite::connection::DbErrorCategory::Cancelled => {
                    transport::ErrorCategory::Cancelled
                }
                persistence_sqlite::connection::DbErrorCategory::Internal => {
                    transport::ErrorCategory::Internal
                }
            },
            Self::Io(error)
                if error.get_ref().is_some_and(|error| {
                    error.is::<source_kernel::source_runtime::SourceInvalidated>()
                }) =>
            {
                transport::ErrorCategory::Validation
            }
            Self::Io(_) => transport::ErrorCategory::Io,
            Self::NotFound(_) => transport::ErrorCategory::Validation,
            Self::Unsupported(_) => transport::ErrorCategory::Unsupported,
            Self::Other(_) => transport::ErrorCategory::Internal,
            Self::Cancelled => transport::ErrorCategory::Cancelled,
            Self::File(error) => transport::ServiceErrorCategory::category(error),
            Self::Lineage(_) | Self::LineageModel(_) | Self::Identity(_) => {
                transport::ErrorCategory::Internal
            }
        }
    }
}

impl From<source_kernel::source_db::ReadySourceError> for ReportError {
    fn from(error: source_kernel::source_db::ReadySourceError) -> Self {
        match error {
            source_kernel::source_db::ReadySourceError::Db(error) => Self::Db(error),
            source_kernel::source_db::ReadySourceError::NotFound { .. }
            | source_kernel::source_db::ReadySourceError::NotReady { .. } => {
                Self::NotFound(error.to_string())
            }
            source_kernel::source_db::ReadySourceError::UnsupportedPlatform { .. } => {
                Self::Unsupported(error.to_string())
            }
        }
    }
}
