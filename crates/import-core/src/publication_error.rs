#[derive(Debug, thiserror::Error)]
pub enum ProcessingPublicationError {
    #[error("analysis result has no confirmed receipt")]
    Unconfirmed,
    #[error("analysis result differs from its confirmed receipt")]
    ReceiptMismatch,
    #[error("analysis capability {field} value {value} exceeds the persistence range")]
    CountOutOfRange { field: &'static str, value: u64 },
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Receipt(#[from] persistence_sqlite::repositories::StructureReceiptError),
    #[error(transparent)]
    Encoding(#[from] serde_json::Error),
}

impl domain::error::ServiceErrorCategory for ProcessingPublicationError {
    fn category(&self) -> domain::error::ErrorCategory {
        use domain::error::{ErrorCategory, ServiceErrorCategory};
        match self {
            Self::Unconfirmed | Self::ReceiptMismatch => ErrorCategory::Validation,
            Self::CountOutOfRange { .. } | Self::Encoding(_) => ErrorCategory::Internal,
            Self::Database(error) => ServiceErrorCategory::category(error),
            Self::Receipt(error) => match error {
                persistence_sqlite::repositories::StructureReceiptError::Database(error) => {
                    ServiceErrorCategory::category(error)
                }
                persistence_sqlite::repositories::StructureReceiptError::Conflict
                | persistence_sqlite::repositories::StructureReceiptError::StaleDependencies
                | persistence_sqlite::repositories::StructureReceiptError::LostOwner
                | persistence_sqlite::repositories::StructureReceiptError::Binding => {
                    ErrorCategory::Validation
                }
                _ => ErrorCategory::Internal,
            },
        }
    }
}
