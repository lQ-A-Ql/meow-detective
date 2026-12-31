mod activities;
mod activity_counts;
mod activity_query;
mod availability;
mod binding_progress;
mod bootstrap;
mod capabilities;
mod checkpoints;
mod completion;
mod definitions;
mod dependencies;
mod discovery_budget;
mod events;
mod goal_results;
mod inventory_reuse;
mod job_query;
mod lifecycle;
mod lineage_progress;
mod pagination;
mod processing_query;
mod records;
mod recovery;
mod registration;
mod retry_inputs;
mod runtime_queries;
mod source_query;
mod storage;
mod targets;
mod window_outputs;

pub use binding_progress::RunBindingProgress;
pub use capabilities::RunCapabilityProducer;
pub use lineage_progress::ActivityLineageState;
pub use pagination::{RunPage, RunPageCursor, RunPageRequest};
pub use records::{
    RunActivity, RunActivityRegistration, RunActivityUpdate, RunAttemptRecord, RunCheckpoint,
    RunCreation, RunEvent, RunEventRecord, RunRecord, RunRegistration,
};
pub use storage::{
    MAX_DEPENDENCIES, MAX_RECORD_BYTES, MAX_REGISTRATION_BATCH, MAX_REGISTRATION_BYTES,
    MAX_REGISTRATION_DEPENDENCIES,
};

use domain::structure::StructureRunError;
use rusqlite::Connection;

use crate::DbError;

pub type RunRepoResult<T> = Result<T, RunRepoError>;

#[derive(Debug, thiserror::Error)]
pub enum RunRepoError {
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Model(#[from] StructureRunError),
    #[error(transparent)]
    Receipt(#[from] super::structure_receipt_repo::StructureReceiptError),
    #[error("structure run content conflicts with its immutable identity: {0}")]
    Conflict(&'static str),
    #[error("structure run or attempt is missing")]
    NotFound,
    #[error("structure run update lost its current attempt owner")]
    LostOwner,
    #[error("structure run record is invalid: {0}")]
    Invalid(&'static str),
    #[error("structure run storage bound was exceeded: {0}")]
    Limit(&'static str),
    #[error("structure run page cursor does not match this query")]
    InvalidCursor,
    #[error("structure run activity dependency contains a cycle")]
    DependencyCycle,
}

impl From<rusqlite::Error> for RunRepoError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(DbError::from(error))
    }
}

impl From<serde_json::Error> for RunRepoError {
    fn from(_: serde_json::Error) -> Self {
        Self::Invalid("stored JSON")
    }
}

pub struct StructureRunRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> StructureRunRepo<'a, M> {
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
