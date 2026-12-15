use thiserror::Error;

#[derive(Debug, Error)]
pub enum AnalysisServiceError {
    #[error("{0}")]
    Bolt(#[from] evidence_access::bolt_reader_service::BoltReadError),
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("source scope error: {0}")]
    Scope(#[from] evidence_access::source_runtime::content::ContentError),
    #[error("read error: {0}")]
    Read(String),
    #[error("artifact extraction error: {0}")]
    Extraction(String),
    #[error("corrupt evidence input: {0}")]
    CorruptInput(String),
    #[error("{0} not found: {1}")]
    NotFound(&'static str, String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("unsupported analysis capability: {0}")]
    Unsupported(String),
    #[error("analysis extraction cancelled")]
    Cancelled,
    #[error("analysis result generation is no longer available")]
    ResultRetired,
    #[error("{0}")]
    Other(String),
}

impl From<rusqlite::Error> for AnalysisServiceError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(persistence_sqlite::DbError::from(e))
    }
}

impl From<domain::SourceScopedIdError> for AnalysisServiceError {
    fn from(error: domain::SourceScopedIdError) -> Self {
        Self::InvalidInput(error.to_string())
    }
}

impl From<artifacts_browser::BrowserError> for AnalysisServiceError {
    fn from(error: artifacts_browser::BrowserError) -> Self {
        match error {
            artifacts_browser::BrowserError::Cancelled => Self::Cancelled,
            artifacts_browser::BrowserError::Io(error) => Self::Io(error),
            error @ (artifacts_browser::BrowserError::Unsupported(_)
            | artifacts_browser::BrowserError::InputLimit) => Self::Unsupported(error.to_string()),
            error => Self::Extraction(error.to_string()),
        }
    }
}

impl From<source_kernel::source_db::ReadySourceError> for AnalysisServiceError {
    fn from(error: source_kernel::source_db::ReadySourceError) -> Self {
        match error {
            source_kernel::source_db::ReadySourceError::Db(error) => Self::Db(error),
            source_kernel::source_db::ReadySourceError::NotFound { data_source_id, .. } => {
                Self::NotFound("Data source", data_source_id)
            }
            source_kernel::source_db::ReadySourceError::NotReady { .. } => {
                Self::InvalidInput(error.to_string())
            }
            source_kernel::source_db::ReadySourceError::UnsupportedPlatform { .. } => {
                Self::Unsupported(error.to_string())
            }
        }
    }
}

impl AnalysisServiceError {
    pub(crate) fn unsupported_platform(reason: impl Into<String>) -> Self {
        Self::Unsupported(format!("data source platform: {}", reason.into()))
    }

    pub(crate) fn platform_mismatch(
        capability: &str,
        source_platform: domain::DataSourcePlatform,
        capability_platform: domain::DataSourcePlatform,
    ) -> Self {
        Self::Unsupported(format!(
            "analysis capability `{capability}` belongs to {capability_platform}, not {source_platform}"
        ))
    }
}

impl domain::error::ServiceErrorCategory for AnalysisServiceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Bolt(error) => error.category(),
            Self::Db(_) | Self::Io(_) | Self::Read(_) | Self::Scope(_) => {
                domain::error::ErrorCategory::Io
            }
            Self::Extraction(_) | Self::CorruptInput(_) => domain::error::ErrorCategory::Parser,
            Self::NotFound(_, _) | Self::InvalidInput(_) => {
                domain::error::ErrorCategory::Validation
            }
            Self::Unsupported(_) => domain::error::ErrorCategory::Unsupported,
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
            Self::ResultRetired => domain::error::ErrorCategory::Validation,
            Self::Other(_) => domain::error::ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        matches!(self, Self::ResultRetired).then_some("ANALYSIS_RESULT_RETIRED")
    }

    fn recoverable(&self) -> Option<bool> {
        if let Self::Bolt(error) = self {
            return error.recoverable();
        }
        matches!(self, Self::Cancelled).then_some(true)
    }
}
