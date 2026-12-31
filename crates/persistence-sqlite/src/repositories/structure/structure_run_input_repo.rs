mod authorization;
mod capture;
mod pagination;
mod query;
mod record;
mod write;

pub use pagination::{RunInputCursor, RunInputPage, RunInputPageRequest};
pub use record::{RunInputRecord, RunInputStatistics};

use domain::structure::{
    BootstrapActivityError, CanonicalIdentityError, StructureBootstrapError, StructureRunError,
    StructureSubmissionError,
};
use rusqlite::Connection;

pub const MAX_RUN_INPUT_BYTES: usize = 256 * 1024;
pub const MAX_RUN_INPUT_PAGE_ROWS: u16 = 512;
pub const MAX_RUN_INPUT_PAGE_BYTES: u32 = 4 * 1024 * 1024;

pub type StructureRunInputResult<T> = Result<T, StructureRunInputError>;

#[derive(Debug, thiserror::Error)]
pub enum StructureRunInputError {
    #[error(transparent)]
    Database(#[from] crate::DbError),
    #[error(transparent)]
    Activity(#[from] BootstrapActivityError),
    #[error(transparent)]
    Bootstrap(#[from] StructureBootstrapError),
    #[error(transparent)]
    Run(#[from] StructureRunError),
    #[error(transparent)]
    Submission(#[from] StructureSubmissionError),
    #[error(transparent)]
    Canonical(#[from] CanonicalIdentityError),
    #[error(transparent)]
    RunStorage(#[from] super::structure_run_repo::RunRepoError),
    #[error(transparent)]
    Intake(#[from] super::structure_intake_repo::StructureIntakeError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("structure run input write requires an existing SQLite write transaction")]
    WriteTransactionRequired,
    #[error("structure run input no longer has its current run owner")]
    LostOwner,
    #[error("structure run input authorization does not match its activity or ticket")]
    Authorization,
    #[error("structure run input does not match its completed activity")]
    ActivityOutcome,
    #[error("structure run input does not match its terminal intake")]
    IntakeOutcome,
    #[error("structure run input capture differs from its exact historical source record")]
    StaleCapture,
    #[error("structure run input identity has different immutable content")]
    Conflict,
    #[error("structure run input exceeds its storage budget")]
    Limit,
    #[error("structure run input page cursor does not match this query")]
    InvalidCursor,
    #[error("structure run input record is invalid")]
    InvalidRecord,
}

impl From<rusqlite::Error> for StructureRunInputError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(crate::DbError::from(error))
    }
}

/// Original bootstrap receipt read through the source store before publishing its case record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunInputSourceReceipt {
    pub source_id: String,
    pub receipt_json: String,
}

pub struct StructureRunInputRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    connection: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> StructureRunInputRepo<'a, M> {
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
