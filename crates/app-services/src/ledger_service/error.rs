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

impl domain::error::ServiceErrorCategory for LedgerServiceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Db(_) => domain::error::ErrorCategory::Io,
            Self::NotFound | Self::Invalid(_) | Self::SnapshotChanged => {
                domain::error::ErrorCategory::Validation
            }
            Self::StatePoisoned => domain::error::ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::SnapshotChanged => Some("LEDGER_SNAPSHOT_CHANGED"),
            _ => None,
        }
    }
}
