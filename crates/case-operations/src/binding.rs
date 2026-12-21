use domain::{
    error::{ErrorCategory, ServiceErrorCategory},
    CaseId,
};
use persistence_sqlite::{repositories::CaseRepo, CaseReadAccess, DbError};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum CaseBindingError {
    #[error("case connection, root, and identity do not match")]
    Mismatch,
    #[error(transparent)]
    Database(#[from] DbError),
}

impl ServiceErrorCategory for CaseBindingError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::Mismatch => ErrorCategory::Validation,
            Self::Database(error) => ServiceErrorCategory::category(error),
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::Mismatch => Some("CASE_CONTEXT_MISMATCH"),
            Self::Database(error) => error.code(),
        }
    }
}

pub fn verify_case_binding(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    id: &CaseId,
) -> Result<(), CaseBindingError> {
    let Some(actual_root) = connection.case_root()? else {
        return Err(CaseBindingError::Mismatch);
    };
    if actual_root != root
        && actual_root.canonicalize().map_err(DbError::from)?
            != root.canonicalize().map_err(DbError::from)?
    {
        return Err(CaseBindingError::Mismatch);
    }
    if CaseRepo::new(connection).find_by_id(id)?.is_none() {
        return Err(CaseBindingError::Mismatch);
    }
    Ok(())
}
