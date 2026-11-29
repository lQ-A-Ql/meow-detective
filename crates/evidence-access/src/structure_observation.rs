use domain::{
    structure::{ObservationIndexError, SourceRevisionRef},
    CaseId,
};

mod lvm;
mod prepare;
mod publish;
mod read;

pub use prepare::{prepare_source_observations, PreparedSourceObservations};
pub use read::read_source_observations;

#[derive(Debug, thiserror::Error)]
pub enum StructureObservationError {
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Storage(#[from] persistence_source::fjall::FjallStorageError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Identity(#[from] ObservationIndexError),
    #[error("structure observation publication identity is invalid")]
    InvalidIdentity,
    #[error("structure observation source generation does not match its index")]
    InvalidGeneration,
}

impl From<rusqlite::Error> for StructureObservationError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.into())
    }
}

pub struct ObservationPublication<'a> {
    pub case_id: &'a CaseId,
    pub source: &'a SourceRevisionRef,
    pub acquisition_id: &'a str,
    pub attempt_id: &'a str,
    pub generation: &'a str,
    pub receipt: &'a str,
}
