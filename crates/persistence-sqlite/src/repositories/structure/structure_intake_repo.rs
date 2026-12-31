mod completion;
mod records;
mod recovery;
mod storage;

use rusqlite::Connection;

pub use records::{StructureIntakeRecord, StructureIntakeState};

#[derive(Debug, thiserror::Error)]
pub enum StructureIntakeError {
    #[error("structure intake authorization is invalid")]
    InvalidAuthorization,
    #[error("structure intake locator is invalid")]
    InvalidLocator,
    #[error("structure intake authorization conflicts with an existing ticket")]
    ConflictingAuthorization,
    #[error("structure intake ticket is unavailable in the requested case")]
    NotFound,
    #[error("structure intake execution owner is no longer current")]
    LostOwner,
    #[error("structure intake capture does not match its authorized source")]
    SourceMismatch,
    #[error(transparent)]
    Database(#[from] crate::DbError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub struct StructureIntakeRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    connection: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> StructureIntakeRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(connection: &'a Connection) -> Self {
        Self {
            connection,
            mode: std::marker::PhantomData,
        }
    }
}

fn validate_owner(owner: &str) -> Result<(), StructureIntakeError> {
    if owner.trim().is_empty() || owner.len() > 1024 || owner.chars().any(char::is_control) {
        return Err(StructureIntakeError::InvalidAuthorization);
    }
    Ok(())
}
