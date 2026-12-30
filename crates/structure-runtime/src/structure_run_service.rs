mod bootstrap;
mod bootstrap_control;
mod bootstrap_observation;
mod completion;
mod completion_scopes;
mod content;
mod execution;
mod import_recording;
mod input_seeds;
mod production_registry;
mod submission;
mod validated;

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use domain::structure::{RunOwner, StructureRunError, StructureSubmissionError};
use persistence_sqlite::repositories::RunControlError;
use persistence_sqlite::repositories::RunRepoError;
use persistence_sqlite::repositories::StructureIntakeError;

pub use execution::execute_structure_run;
pub(crate) use execution::execute_validated_run;
pub use submission::submit_structure_run;
pub(crate) use validated::ValidatedRun;

pub const STRUCTURE_SUBMISSION_SCHEMA: &str = "structure-submission-v1";
pub const STRUCTURE_ENGINE_VERSION: &str = "structure-runtime/3";
pub const STRUCTURE_RUN_POLICY: &str = "structure-production/1";

pub(crate) fn storage_discovery(submission: &domain::structure::StructureSubmission) -> bool {
    submission.import_options.is_none()
        && submission.targets.is_empty()
        && submission
            .goals
            .contains(&domain::structure::StructureGoal::Inventory)
        && submission.adapter_hints.contains("native-collection")
}

pub struct StructureRunExecution<'a> {
    pub connection: &'a mut persistence_sqlite::CaseWriteSession,
    pub case_root: &'a Path,
    pub active_case_id: &'a domain::CaseId,
    pub owner: &'a RunOwner,
    pub cancel: &'a Arc<AtomicBool>,
    pub capabilities: &'a dyn crate::structure_runtime::RuntimeCapabilityPort,
}

#[derive(Debug, thiserror::Error)]
pub enum StructureRunServiceError {
    #[error(transparent)]
    Cancellation(#[from] source_kernel::task_runtime::TaskCancellationError),
    #[error("structure run belongs to another case")]
    CaseMismatch,
    #[error("structure run request binding is invalid")]
    InvalidRequest,
    #[error("structure run is not queued for the supplied owner")]
    NotQueued,
    #[error(transparent)]
    Submission(#[from] StructureSubmissionError),
    #[error(transparent)]
    Model(#[from] StructureRunError),
    #[error(transparent)]
    Storage(#[from] RunRepoError),
    #[error(transparent)]
    Intake(#[from] StructureIntakeError),
    #[error(transparent)]
    Bootstrap(#[from] crate::structure_intake_service::StructureIntakeServiceError),
    #[error(transparent)]
    Catalog(#[from] import_core::catalog::NativeCatalogError),
    #[error(transparent)]
    ImportProfile(#[from] import_core::catalog::ImportProfileOutputError),
    #[error(transparent)]
    StepRecording(#[from] source_kernel::storage::StepRecorderError),
    #[error(transparent)]
    BootstrapActivity(#[from] domain::structure::BootstrapActivityError),
    #[error(transparent)]
    RunInput(#[from] persistence_sqlite::repositories::StructureRunInputError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Receipt(#[from] persistence_sqlite::repositories::StructureReceiptError),
    #[error(transparent)]
    Runtime(#[from] crate::structure_runtime::RuntimeError),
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

impl From<RunControlError> for StructureRunServiceError {
    fn from(error: RunControlError) -> Self {
        crate::structure_runtime::RuntimeError::from(
            crate::structure_runtime::target_control::TargetControlError::from(error),
        )
        .into()
    }
}

impl domain::error::ServiceErrorCategory for StructureRunServiceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::ImportProfile(error) => domain::error::ServiceErrorCategory::category(error),
            Self::StepRecording(error) => domain::error::ServiceErrorCategory::category(error),
            Self::CaseMismatch => domain::error::ErrorCategory::Security,
            Self::InvalidRequest
            | Self::NotQueued
            | Self::Submission(_)
            | Self::Model(_)
            | Self::Runtime(crate::structure_runtime::RuntimeError::AnalysisProfile(_)) => {
                domain::error::ErrorCategory::Validation
            }
            Self::Io(_) | Self::Access(_) => domain::error::ErrorCategory::Io,
            _ => domain::error::ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::ImportProfile(error) => domain::error::ServiceErrorCategory::code(error),
            _ => Some("STRUCTURE_RUN"),
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        match self {
            Self::ImportProfile(error) => domain::error::ServiceErrorCategory::user_message(error),
            _ => Some("The structure run could not be completed"),
        }
    }
}
