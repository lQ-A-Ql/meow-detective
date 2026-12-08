#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),
    #[error("published search input changed")]
    InputChanged,
    #[error("search index error: {0}")]
    Index(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error(transparent)]
    Resources(#[from] source_kernel::resource_budget::ResourceError),
    #[error("{0}")]
    Other(String),
}

impl domain::error::ServiceErrorCategory for SearchError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Db(_) | Self::Io(_) | Self::Storage(_) => domain::error::ErrorCategory::Io,
            Self::Index(_) => domain::error::ErrorCategory::Parser,
            Self::NotFound(_) | Self::InvalidInput(_) | Self::InputChanged => {
                domain::error::ErrorCategory::Validation
            }
            Self::Unsupported(_) => domain::error::ErrorCategory::Unsupported,
            Self::Resources(error) => domain::error::ServiceErrorCategory::category(error),
            Self::Other(_) => domain::error::ErrorCategory::Internal,
        }
    }
}

impl From<source_kernel::source_db::ReadySourceError> for SearchError {
    fn from(error: source_kernel::source_db::ReadySourceError) -> Self {
        match error {
            source_kernel::source_db::ReadySourceError::Db(error) => Self::Db(error),
            source_kernel::source_db::ReadySourceError::UnsupportedPlatform { .. } => {
                Self::Unsupported(error.to_string())
            }
            source_kernel::source_db::ReadySourceError::NotFound { .. } => {
                Self::NotFound(error.to_string())
            }
            source_kernel::source_db::ReadySourceError::NotReady { .. } => {
                Self::InvalidInput(error.to_string())
            }
        }
    }
}
