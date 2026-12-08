use domain::error::{ErrorCategory, ServiceErrorCategory};
use persistence_sqlite::{
    repositories::evidence_lineage_repo::LineageRepoError, DbError, DbErrorCategory,
};

#[derive(Debug, thiserror::Error)]
pub enum EvidenceLineageQueryError {
    #[error("evidence lineage query parameters are invalid")]
    InvalidRequest,
    #[error("evidence lineage is unavailable in the active case")]
    Unavailable,
    #[error("evidence lineage cursor is invalid or expired")]
    InvalidCursor,
    #[error("evidence lineage snapshot is no longer available")]
    SnapshotChanged,
    #[error("evidence lineage page cannot contain the next result")]
    PageBudget,
    #[error("evidence lineage query exceeds its traversal bounds")]
    QueryLimit,
    #[error("evidence lineage contains an invalid stored record")]
    InvalidStoredRecord,
    #[error("evidence lineage query session is unavailable")]
    SessionUnavailable,
    #[error("evidence lineage database query failed")]
    Database(DbErrorCategory),
}

impl From<LineageRepoError> for EvidenceLineageQueryError {
    fn from(error: LineageRepoError) -> Self {
        match error {
            LineageRepoError::Database(error) => Self::from(error),
            LineageRepoError::InvalidCursor => Self::SnapshotChanged,
            LineageRepoError::Limit(_) => Self::QueryLimit,
            _ => Self::InvalidStoredRecord,
        }
    }
}

impl From<DbError> for EvidenceLineageQueryError {
    fn from(error: DbError) -> Self {
        Self::Database(error.category())
    }
}

impl From<rusqlite::Error> for EvidenceLineageQueryError {
    fn from(error: rusqlite::Error) -> Self {
        Self::from(DbError::from(error))
    }
}

impl ServiceErrorCategory for EvidenceLineageQueryError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidRequest | Self::PageBudget | Self::QueryLimit => ErrorCategory::Validation,
            Self::Unavailable | Self::InvalidCursor | Self::SnapshotChanged => {
                ErrorCategory::Security
            }
            Self::InvalidStoredRecord | Self::SessionUnavailable => ErrorCategory::Internal,
            Self::Database(category) => match category {
                DbErrorCategory::Io => ErrorCategory::Io,
                DbErrorCategory::Timeout => ErrorCategory::Timeout,
                DbErrorCategory::Cancelled => ErrorCategory::Cancelled,
                DbErrorCategory::Internal => ErrorCategory::Internal,
            },
        }
    }

    fn code(&self) -> Option<&'static str> {
        Some(match self {
            Self::InvalidRequest => "LINEAGE_QUERY_INVALID_REQUEST",
            Self::Unavailable => "LINEAGE_QUERY_UNAVAILABLE",
            Self::InvalidCursor => "LINEAGE_QUERY_INVALID_CURSOR",
            Self::SnapshotChanged => "LINEAGE_QUERY_SNAPSHOT_CHANGED",
            Self::PageBudget => "LINEAGE_QUERY_PAGE_BUDGET",
            Self::QueryLimit => "LINEAGE_QUERY_LIMIT",
            Self::InvalidStoredRecord => "LINEAGE_QUERY_INVALID_RECORD",
            Self::SessionUnavailable => "LINEAGE_QUERY_SESSION",
            Self::Database(_) => "LINEAGE_QUERY_DATABASE",
        })
    }

    fn user_message(&self) -> Option<&'static str> {
        Some(match self {
            Self::InvalidRequest => "The evidence lineage query parameters are invalid",
            Self::Unavailable => "The evidence reference is unavailable in the active case",
            Self::InvalidCursor | Self::SnapshotChanged => {
                "The evidence lineage cursor is invalid or expired"
            }
            Self::PageBudget => "The page byte budget cannot contain this lineage result",
            Self::QueryLimit => "The evidence lineage query exceeds its traversal bounds",
            _ => "The evidence lineage could not be queried",
        })
    }
}
