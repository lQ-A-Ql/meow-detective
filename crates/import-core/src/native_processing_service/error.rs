use super::NativeProcessingKind;

#[derive(Debug, thiserror::Error)]
pub enum NativeProcessingError {
    #[error("native processing requires an autocommit case connection")]
    ActiveTransaction,
    #[error("native processing request field '{0}' is invalid")]
    InvalidRequest(&'static str),
    #[error("native processing source does not belong to the supplied case")]
    SourceScope,
    #[error("native processing requires a published source catalog")]
    CatalogUnavailable,
    #[error("{kind:?} cannot consume the source's registered input capabilities")]
    UnsupportedInput { kind: NativeProcessingKind },
    #[error("native processing was cancelled")]
    Cancelled,
    #[error("native processing input or output generation changed")]
    GenerationChanged,
    #[error("native processing count exceeds its integer range")]
    CountOverflow,
    #[error("native processing output is unavailable: {0}")]
    OutputUnavailable(&'static str),
    #[error("native artifact processing has {count} evidence-read failures")]
    ArtifactReadFailures {
        count: u64,
        diagnostics: Vec<String>,
    },
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),
    #[error(transparent)]
    Analysis(#[from] analysis_core::analysis_service::AnalysisServiceError),
    #[error(transparent)]
    Evidence(#[from] evidence_access::file_service::FileServiceError),
    #[error(transparent)]
    Index(#[from] search::indexer::tantivy_writer::IndexError),
    #[error(transparent)]
    Resource(#[from] source_kernel::resource_budget::ResourceError),
    #[error(transparent)]
    Search(#[from] crate::import_analysis::ImportAnalysisError),
    #[error(transparent)]
    Timeline(#[from] crate::timeline_projection::TimelineProjectionError),
    #[error(transparent)]
    Platform(#[from] domain::DataSourcePlatformParseError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl From<rusqlite::Error> for NativeProcessingError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.into())
    }
}

impl domain::error::ServiceErrorCategory for NativeProcessingError {
    fn category(&self) -> domain::error::ErrorCategory {
        use domain::error::ErrorCategory;
        match self {
            Self::Cancelled => ErrorCategory::Cancelled,
            Self::SourceScope => ErrorCategory::Security,
            Self::UnsupportedInput { .. } | Self::Platform(_) => ErrorCategory::Unsupported,
            Self::ActiveTransaction
            | Self::InvalidRequest(_)
            | Self::CatalogUnavailable
            | Self::GenerationChanged => ErrorCategory::Validation,
            Self::Database(error) => match error.category() {
                persistence_sqlite::DbErrorCategory::Cancelled => ErrorCategory::Cancelled,
                persistence_sqlite::DbErrorCategory::Timeout => ErrorCategory::Timeout,
                persistence_sqlite::DbErrorCategory::Io => ErrorCategory::Io,
                persistence_sqlite::DbErrorCategory::Internal => ErrorCategory::Internal,
            },
            Self::Io(_) | Self::Storage(_) | Self::ArtifactReadFailures { .. } => ErrorCategory::Io,
            Self::Analysis(error) => domain::error::ServiceErrorCategory::category(error),
            Self::Evidence(error) => domain::error::ServiceErrorCategory::category(error),
            Self::Index(_) => ErrorCategory::Internal,
            Self::Resource(error) => domain::error::ServiceErrorCategory::category(error),
            Self::Search(error) => domain::error::ServiceErrorCategory::category(error),
            Self::Timeline(error) => domain::error::ServiceErrorCategory::category(error),
            Self::CountOverflow | Self::OutputUnavailable(_) | Self::Json(_) => {
                ErrorCategory::Internal
            }
        }
    }
}
