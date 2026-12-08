#[derive(Debug, thiserror::Error)]
pub enum CatalogPublicationError {
    #[error("catalog publication input changed")]
    SourceChanged,
    #[error("catalog publication activity owner changed")]
    LostOwner,
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl domain::error::ServiceErrorCategory for CatalogPublicationError {
    fn category(&self) -> domain::error::ErrorCategory {
        use domain::error::{ErrorCategory, ServiceErrorCategory};
        match self {
            Self::SourceChanged | Self::LostOwner => ErrorCategory::Validation,
            Self::Database(error) => ServiceErrorCategory::category(error),
            Self::Io(error) => match error.kind() {
                std::io::ErrorKind::Interrupted => ErrorCategory::Cancelled,
                std::io::ErrorKind::TimedOut => ErrorCategory::Timeout,
                _ => ErrorCategory::Io,
            },
        }
    }
}
