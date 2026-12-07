#[derive(Debug, thiserror::Error)]
pub enum LedgerServiceError {
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error("ledger entry or batch not found")]
    NotFound,
    #[error("invalid ledger request: {0}")]
    Invalid(String),
    #[error("ledger snapshot changed; refresh the ledger")]
    SnapshotChanged,
    #[error("ledger snapshot state lock is poisoned")]
    StatePoisoned,
}

impl transport::ServiceErrorCategory for LedgerServiceError {
    fn category(&self) -> transport::ErrorCategory {
        match self {
            Self::Db(_) => transport::ErrorCategory::Io,
            Self::NotFound | Self::Invalid(_) | Self::SnapshotChanged => {
                transport::ErrorCategory::Validation
            }
            Self::StatePoisoned => transport::ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::SnapshotChanged => Some("LEDGER_SNAPSHOT_CHANGED"),
            _ => None,
        }
    }
}
