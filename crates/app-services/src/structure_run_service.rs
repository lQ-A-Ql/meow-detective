mod bootstrap;
mod completion;
mod content;
mod execution;
mod submission;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use domain::structure::{RunOwner, StructureRunError, StructureSubmissionError};
use persistence_sqlite::repositories::{
    structure_intake_repo::StructureIntakeError, structure_run_repo::RunRepoError,
};

pub use execution::execute_structure_run;
pub use submission::submit_structure_run;

pub const STRUCTURE_SUBMISSION_SCHEMA: &str = "structure-submission-v1";
pub const STRUCTURE_ENGINE_VERSION: &str = "structure-runtime/3";
pub const STRUCTURE_RUN_POLICY: &str = "structure-production/1";

pub struct StructureRunExecution<'a> {
    pub connection: &'a rusqlite::Connection,
    pub case_root: &'a Path,
    pub active_case_id: &'a domain::CaseId,
    pub owner: &'a RunOwner,
    pub cancel: &'a AtomicBool,
}

#[derive(Debug, thiserror::Error)]
pub enum StructureRunServiceError {
    #[error("structure run belongs to another case")]
    CaseMismatch,
    #[error("structure run request binding is invalid")]
    InvalidRequest,
    #[error("structure run is not queued for the supplied owner")]
    NotQueued,
    #[error("structure run contains an operation that is not admitted by this executor")]
    UnsupportedOperation,
    #[error(transparent)]
    Submission(#[from] StructureSubmissionError),
    #[error(transparent)]
    Model(#[from] StructureRunError),
    #[error(transparent)]
    Storage(#[from] RunRepoError),
    #[error(transparent)]
    Intake(#[from] StructureIntakeError),
    #[error(transparent)]
    Bootstrap(#[from] evidence_access::structure_intake_service::StructureIntakeServiceError),
    #[error(transparent)]
    BootstrapActivity(#[from] domain::structure::BootstrapActivityError),
    #[error(transparent)]
    RunInput(
        #[from] persistence_sqlite::repositories::structure_run_input_repo::StructureRunInputError,
    ),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Runtime(#[from] source_reconstruction::structure_runtime::RuntimeError),
    #[error(transparent)]
    Access(#[from] evidence_access::structure_access::TargetAccessError),
    #[error("structure run finalization failed and its interrupted state could not be saved")]
    FinalizationRecovery {
        finalization: Box<StructureRunServiceError>,
        recovery: RunRepoError,
    },
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
