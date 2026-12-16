mod acceptance;
mod job_submission;
mod outcome;
mod outcome_counts;
mod preparation;
mod processing;
mod recovery;
mod submission;

use std::path::Path;

use domain::{CaseId, JobId};
use import_core::pipeline::ImportSourceConfig;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::RunCreation;
use source_kernel::resources::ResourceError;
use source_reconstruction::cluster_service::LinuxEvidenceSetImportPlan;

use crate::structure_intake_service::StructureIntakeServiceError;

pub use crate::structure_runtime::native_processing::NativeProcessingSelection;
pub(crate) use acceptance::manifest_failure;
pub use acceptance::prepare_accepted_import;
pub use job_submission::{replay_import_job, submit_import_job, ImportJobRequest};
pub use outcome::publish_import_outcome;
pub(crate) use outcome::publish_validated_import_outcome;
pub(crate) use outcome_counts::collect as collect_outcome;
pub(crate) use outcome_counts::OutcomeReport;
pub use processing::{
    submit_structure_processing, submit_structure_processing_in_transaction,
    StructureProcessingRequest,
};
pub use recovery::request_identity as import_request_identity;
pub use recovery::{
    recover_pending_manifests, recover_run_manifest, ManifestRecoveryFailure,
    ManifestRecoveryReport, ManifestRecoveryState,
};
pub use submission::{submit_structure_import, submit_structure_import_for_task};

pub struct StructureImportRequest<
    'a,
    S: persistence_sqlite::CaseReadAccess + ?Sized = persistence_sqlite::CaseWriteSession,
> {
    pub connection: &'a mut S,
    pub case_root: &'a Path,
    pub case_id: &'a CaseId,
    pub job_id: &'a JobId,
    pub client_request_key: &'a str,
    pub sources: Vec<ImportSourceConfig>,
    pub evidence_set: Option<&'a LinuxEvidenceSetImportPlan>,
    pub max_import_workers: Option<usize>,
    pub max_analysis_workers: Option<usize>,
    pub analysis_mode: ImportAnalysisMode,
}

#[derive(Debug, thiserror::Error)]
pub enum StructureImportError {
    #[error("structure import requires at least one authorized source")]
    EmptySources,
    #[error(transparent)]
    Manifest(#[from] ManifestRecoveryFailure),
    #[error("the import result is unavailable: {0:?}")]
    ResultRecovery(domain::structure::RunRecoveryCode),
    #[error("structure import input settings do not match its evidence set")]
    InputSettings,
    #[error("structure import source kind cannot be authorized")]
    SourceKind,
    #[error(transparent)]
    Intake(#[from] crate::structure_intake_service::StructureIntakeServiceError),
    #[error(transparent)]
    Catalog(#[from] import_core::catalog::NativeCatalogError),
    #[error(transparent)]
    Submission(Box<crate::structure_run_service::StructureRunServiceError>),
    #[error(transparent)]
    Model(#[from] domain::structure::StructureSubmissionError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    RunStorage(#[from] persistence_sqlite::repositories::RunRepoError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Collection(#[from] source_reconstruction::cluster_service::ClusterServiceError),
}

pub type StructureImportResult = Result<RunCreation, StructureImportError>;

impl From<crate::structure_run_service::StructureRunServiceError> for StructureImportError {
    fn from(error: crate::structure_run_service::StructureRunServiceError) -> Self {
        Self::Submission(Box::new(error))
    }
}

impl domain::error::ServiceErrorCategory for StructureImportError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Intake(StructureIntakeServiceError::Resource(error)) => error.category(),
            Self::EmptySources | Self::InputSettings | Self::Model(_) => {
                domain::error::ErrorCategory::Validation
            }
            Self::Manifest(ManifestRecoveryFailure::WriteUnavailable) => {
                domain::error::ErrorCategory::Io
            }
            Self::Manifest(_) | Self::ResultRecovery(_) => domain::error::ErrorCategory::Validation,
            Self::SourceKind => domain::error::ErrorCategory::Unsupported,
            Self::Intake(_) | Self::Catalog(_) | Self::Submission(_) | Self::Collection(_) => {
                domain::error::ErrorCategory::Parser
            }
            Self::Database(_) | Self::RunStorage(_) | Self::Identity(_) => {
                domain::error::ErrorCategory::Internal
            }
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::Intake(StructureIntakeServiceError::Resource(ResourceError::Busy)) => {
                Some("RESOURCE_BUSY")
            }
            Self::Intake(StructureIntakeServiceError::Resource(error)) => error.code(),
            _ => Some("STRUCTURE_IMPORT"),
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        match self {
            Self::InputSettings => Some(
                "Import settings or input changed; close the dialog and confirm a new import operation.",
            ),
            Self::Intake(StructureIntakeServiceError::Resource(ResourceError::Busy)) => {
                Some("Evidence preparation resources are busy")
            }
            Self::Intake(StructureIntakeServiceError::Resource(error)) => error.user_message(),
            _ => Some("The import request could not be prepared"),
        }
    }

    fn recoverable(&self) -> Option<bool> {
        match self {
            Self::Intake(StructureIntakeServiceError::Resource(ResourceError::Busy)) => Some(true),
            Self::Intake(StructureIntakeServiceError::Resource(error)) => error.recoverable(),
            _ => None,
        }
    }

    fn safe_details(&self) -> Option<serde_json::Value> {
        match self {
            Self::Intake(StructureIntakeServiceError::Resource(error)) => error.safe_details(),
            _ => None,
        }
    }
}
