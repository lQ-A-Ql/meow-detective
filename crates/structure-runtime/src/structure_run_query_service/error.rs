use domain::error::{ErrorCategory, ServiceErrorCategory};
use persistence_sqlite::{
    repositories::{
        structure_receipt_repo::StructureReceiptError,
        structure_run_input_repo::StructureRunInputError, structure_run_repo::RunRepoError,
    },
    DbError, DbErrorCategory,
};

#[derive(Debug, thiserror::Error)]
pub enum StructureRunQueryError {
    #[error("structure run query parameters are invalid")]
    InvalidRequest,
    #[error("structure run is unavailable in the active case")]
    Unavailable,
    #[error("structure run cursor is invalid or no longer available")]
    InvalidCursor,
    #[error("structure run cursor belongs to an earlier attempt or session")]
    SnapshotChanged,
    #[error("structure run page exceeds the requested byte budget")]
    PageBudget,
    #[error("structure run contains an invalid stored query record")]
    InvalidStoredRecord,
    #[error("structure run database query failed")]
    Database(DbErrorCategory),
    #[error("structure run query session is unavailable")]
    SessionUnavailable,
}

impl From<RunRepoError> for StructureRunQueryError {
    fn from(error: RunRepoError) -> Self {
        match error {
            RunRepoError::Database(error) => Self::from(error),
            RunRepoError::NotFound => Self::Unavailable,
            RunRepoError::InvalidCursor => Self::InvalidCursor,
            RunRepoError::Limit(_) => Self::PageBudget,
            _ => Self::InvalidStoredRecord,
        }
    }
}

impl From<StructureReceiptError> for StructureRunQueryError {
    fn from(error: StructureReceiptError) -> Self {
        match error {
            StructureReceiptError::Database(error) => Self::from(error),
            _ => Self::InvalidStoredRecord,
        }
    }
}

impl From<StructureRunInputError> for StructureRunQueryError {
    fn from(error: StructureRunInputError) -> Self {
        match error {
            StructureRunInputError::Database(error) => Self::from(error),
            StructureRunInputError::RunStorage(error) => Self::from(error),
            _ => Self::InvalidStoredRecord,
        }
    }
}

impl From<DbError> for StructureRunQueryError {
    fn from(error: DbError) -> Self {
        Self::Database(error.category())
    }
}

impl From<rusqlite::Error> for StructureRunQueryError {
    fn from(error: rusqlite::Error) -> Self {
        Self::from(DbError::from(error))
    }
}

impl ServiceErrorCategory for StructureRunQueryError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidRequest | Self::PageBudget | Self::SnapshotChanged => {
                ErrorCategory::Validation
            }
            Self::Unavailable | Self::InvalidCursor => ErrorCategory::Security,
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
            Self::InvalidRequest => "STRUCTURE_QUERY_INVALID_REQUEST",
            Self::Unavailable => "STRUCTURE_QUERY_UNAVAILABLE",
            Self::InvalidCursor => "STRUCTURE_QUERY_INVALID_CURSOR",
            Self::SnapshotChanged => "STRUCTURE_QUERY_SNAPSHOT_CHANGED",
            Self::PageBudget => "STRUCTURE_QUERY_PAGE_BUDGET",
            Self::InvalidStoredRecord => "STRUCTURE_QUERY_INVALID_RECORD",
            Self::Database(_) => "STRUCTURE_QUERY_DATABASE",
            Self::SessionUnavailable => "STRUCTURE_QUERY_SESSION",
        })
    }

    fn user_message(&self) -> Option<&'static str> {
        Some(match self {
            Self::InvalidRequest => "The structure run query parameters are invalid",
            Self::Unavailable => "The structure run is unavailable in the active case",
            Self::InvalidCursor | Self::SnapshotChanged => {
                "The structure run cursor is invalid or expired; restart the query"
            }
            Self::PageBudget => "The requested page byte budget cannot contain this result",
            _ => "The structure run could not be queried",
        })
    }
}
