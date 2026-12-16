/// Errors produced by the temporary RocksDB recovery spool.
#[derive(Debug, thiserror::Error)]
pub enum RecoverySpoolError {
    #[error("RocksDB recovery spool I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("RocksDB recovery spool database operation failed: {0}")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("{0}")]
    InvalidData(String),
    #[error("{0}")]
    Unsupported(String),
}

impl From<rusqlite::Error> for RecoverySpoolError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.into())
    }
}

pub(super) fn spool_error(message: impl Into<String>) -> RecoverySpoolError {
    RecoverySpoolError::InvalidData(format!("RocksDB recovery spool failed: {}", message.into()))
}

pub(super) fn ensure_supported_value_type(value_type: u8) -> Result<(), RecoverySpoolError> {
    if matches!(value_type, 0 | 1 | 2 | 7) {
        Ok(())
    } else {
        Err(RecoverySpoolError::Unsupported(format!(
            "RocksDB recovery does not support value type {value_type:#04x}"
        )))
    }
}

pub(super) fn is_constraint_error(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(code, _)
            if code.code == rusqlite::ErrorCode::ConstraintViolation
    )
}
