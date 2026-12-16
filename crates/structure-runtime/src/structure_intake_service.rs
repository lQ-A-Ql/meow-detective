//! Authorized source intake, immutable input capture and physical identity binding.

mod admission;
mod authorization;
mod capture;
mod completion;
mod context;
mod execution;
mod locator;
mod nested;
mod observation;
mod observed_completion;
mod persistence;
mod registration;

use std::{path::Path, sync::atomic::AtomicBool};

use domain::{
    structure::{
        StructureBootstrapDefinition, StructureBootstrapError, StructureBootstrapSourceKind,
        StructureIntakeRef, StructureSubmission, TargetFailure,
    },
    CaseId,
};
use persistence_sqlite::repositories::structure_intake_repo::StructureIntakeError;
use persistence_sqlite::{CaseReadAccess, CaseReadView, CaseWriteSession};

pub(crate) use authorization::prepare_structure_intake_in_transaction;
pub use authorization::{load_structure_intake_definition, prepare_structure_intake};
pub use execution::{execute_structure_intake, freeze_structure_intake, scan_structure_intake};
pub use observation::{
    begin_structure_intake_observation, fail_structure_intake_observation,
    StructureIntakeObservation,
};
pub use observed_completion::complete_structure_intake_observation;

pub struct PrepareStructureIntake<'a, S: CaseReadAccess + ?Sized = CaseWriteSession> {
    pub connection: &'a mut S,
    pub active_case_id: &'a CaseId,
    pub submission: &'a StructureSubmission,
    pub input: &'a StructureIntakeRef,
    pub source_kind: StructureBootstrapSourceKind,
    pub source_path: &'a Path,
}

pub struct StructureIntakeExecution<'a, S: CaseReadAccess + ?Sized = CaseWriteSession> {
    pub connection: &'a mut S,
    pub case_root: &'a Path,
    pub active_case_id: &'a CaseId,
    pub definition: &'a StructureBootstrapDefinition,
    pub owner_id: &'a str,
    pub cancel: &'a AtomicBool,
    pub deadline_unix_ms: Option<u64>,
    pub validate_publication: Option<&'a IntakePublicationGuard<'a>>,
}

pub type IntakePublicationGuard<'a> =
    dyn Fn(CaseReadView<'_>) -> Result<(), StructureIntakeServiceError> + 'a;

pub struct CapturedStructureIntake {
    definition: StructureBootstrapDefinition,
    owner_id: String,
    case_root: std::path::PathBuf,
    locator: locator::IntakeLocator,
    control: persistence_source::SourceWriteSession,
    captured: capture::CapturedIntake,
}

pub enum StructureIntakeScan {
    Captured(Box<CapturedStructureIntake>),
    Complete(Box<domain::structure::StructureBootstrapResult>),
}

#[derive(Debug, thiserror::Error)]
pub enum StructureIntakeServiceError {
    #[error(transparent)]
    RunControl(
        #[from] persistence_sqlite::repositories::structure_run_control_repo::RunControlError,
    ),
    #[error("structure intake belongs to another active case")]
    CaseMismatch,
    #[error("structure intake authorization is invalid")]
    InvalidAuthorization,
    #[error("structure intake locator is invalid")]
    InvalidLocator,
    #[error("structure intake source is unsupported: {kind:?}")]
    UnsupportedSource { kind: StructureBootstrapSourceKind },
    #[error("structure intake source registration conflicts with another operation")]
    SourceCollision,
    #[error("structure intake execution no longer owns this ticket")]
    LostOwner,
    #[error("structure intake requires a connection without an active transaction")]
    ActiveTransaction,
    #[error("structure intake case directory differs from its database")]
    CaseDirectoryMismatch,
    #[error("structure intake terminal record is incomplete")]
    IncompleteResult,
    #[error("structure intake requires native catalog observation")]
    ObservationRequired,
    #[error("structure intake native observation is incomplete or differs from its input")]
    InvalidObservation,
    #[error(transparent)]
    Resource(#[from] source_kernel::resource_budget::ResourceError),
    #[error("structure intake source I/O failed ({kind:?})")]
    SourceIo {
        kind: std::io::ErrorKind,
        #[source]
        source: std::io::Error,
    },
    #[error("structure intake input failed: {0:?}")]
    Input(TargetFailure),
    #[error(transparent)]
    Bootstrap(#[from] StructureBootstrapError),
    #[error(transparent)]
    Intake(#[from] StructureIntakeError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}
