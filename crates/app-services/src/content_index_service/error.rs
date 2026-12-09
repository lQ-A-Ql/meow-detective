use domain::error::{ErrorCategory, ServiceErrorCategory};

#[derive(Debug, thiserror::Error)]
pub enum ContentIndexError {
    #[error("invalid content index input: {0}")]
    InvalidInput(&'static str),
    #[error("content index input changed")]
    InputChanged,
    #[error("content index catalog coverage is incomplete")]
    IncompleteCoverage,
    #[error("content index workspace is invalid")]
    InvalidWorkspace,
    #[error("content index manifest exceeds its size limit")]
    ManifestLimit,
    #[error("content indexing was cancelled")]
    Cancelled,
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Encoding(#[from] serde_json::Error),
    #[error(transparent)]
    File(#[from] evidence_access::file_service::FileServiceError),
    #[error(transparent)]
    Digest(#[from] evidence_access::digest_service::DigestServiceError),
    #[error(transparent)]
    Index(#[from] search::indexer::tantivy_writer::IndexError),
    #[error(transparent)]
    Projection(#[from] import_core::search_metadata_projection::MetadataProjectionInputChanged),
    #[error(transparent)]
    Publication(#[from] import_core::import_analysis::ImportAnalysisError),
    #[error(transparent)]
    Search(#[from] crate::search_service::SearchError),
    #[error(transparent)]
    Source(#[from] source_kernel::source_db::ReadySourceError),
}

impl ServiceErrorCategory for ContentIndexError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidInput(_) => ErrorCategory::Validation,
            Self::InputChanged | Self::InvalidWorkspace => ErrorCategory::Security,
            Self::IncompleteCoverage => ErrorCategory::Internal,
            Self::ManifestLimit => ErrorCategory::Parser,
            Self::Cancelled => ErrorCategory::Cancelled,
            Self::Database(error) => ServiceErrorCategory::category(error),
            Self::Io(error) => error.category(),
            Self::Encoding(error) => error.category(),
            Self::File(error) => error.category(),
            Self::Digest(error) => error.category(),
            Self::Index(_) => ErrorCategory::Io,
            Self::Projection(error) => error.category(),
            Self::Publication(error) => error.category(),
            Self::Search(error) => error.category(),
            Self::Source(source_kernel::source_db::ReadySourceError::Db(error)) => {
                ServiceErrorCategory::category(error)
            }
            Self::Source(source_kernel::source_db::ReadySourceError::UnsupportedPlatform {
                ..
            }) => ErrorCategory::Unsupported,
            Self::Source(_) => ErrorCategory::Validation,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::InputChanged | Self::Projection(_) => Some("EVIDENCE_BINDING_CHANGED"),
            Self::Cancelled => Some("CANCELLED"),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for ContentIndexError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.into())
    }
}
