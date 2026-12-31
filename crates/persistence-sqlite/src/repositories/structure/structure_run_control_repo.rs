mod attempt_selection;
mod cancel_capability;
mod cancellation;
mod identity;
mod model;
mod preparation_cancellation;
mod query;
mod queued_cancellation;
mod resume;
mod retry;
mod scope;
mod selection_members;
mod storage;

use rusqlite::Connection;

use super::structure_run_repo::RunRepoError;
use crate::DbError;

pub use model::{
    RunAttemptSelection, RunControlRetry, RunControlScope, RunControlSnapshot, RunRetryIntent,
    MAX_CONTROL_BYTES, MAX_CONTROL_TARGETS,
};

pub use queued_cancellation::UnstartedCancellationSettlement;

pub type RunControlResult<T> = Result<T, RunControlError>;

#[derive(Debug, thiserror::Error)]
pub enum RunControlError {
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Run(#[from] RunRepoError),
    #[error("structure control scope is invalid")]
    InvalidScope,
    #[error("structure control contains an unknown or unselected target")]
    UnknownTarget,
    #[error("structure control target already has a complete valid result")]
    TargetComplete,
    #[error("structure control exceeds its bounded storage budget")]
    Limit,
    #[error("structure control lost its current run or attempt owner")]
    LostOwner,
    #[error("structure control request key conflicts with its original selection")]
    Conflict,
    #[error("structure retry requires a retryable attempt")]
    NotRetryable,
    #[error("structure control requires the run's original case job")]
    JobBinding,
    #[error("structure control stored identity is invalid")]
    InvalidRecord,
    #[error("structure control write requires its own immediate transaction")]
    Transaction,
    #[error("structure retry requires its actual attempt selection before input admission")]
    SelectionRequired,
}

impl RunControlError {
    pub fn into_run_error(self) -> RunRepoError {
        match self {
            Self::Database(error) => RunRepoError::Database(error),
            Self::Run(error) => error,
            Self::LostOwner => RunRepoError::LostOwner,
            Self::Limit => RunRepoError::Limit("attempt selection"),
            _ => RunRepoError::Invalid("attempt selection"),
        }
    }
}

impl From<rusqlite::Error> for RunControlError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(DbError::from(error))
    }
}

pub struct StructureRunControlRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> StructureRunControlRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }
}
