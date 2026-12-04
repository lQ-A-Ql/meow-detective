use std::collections::BTreeSet;

use domain::structure::canonical_identity_digest as identity_digest;
use domain::structure::{
    canonical_identity, ActivitySubject, CanonicalIdentityError, CapabilityKind, StructureRequest,
    StructureStage, TargetCoverage, TargetFailure, TargetResult, TargetStatus, WorkIdentity,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivityDefinition {
    pub work: WorkIdentity,
    pub stage: StructureStage,
    pub subject: ActivitySubject,
    pub scope_id: String,
    pub required_capabilities: BTreeSet<CapabilityKind>,
    pub requested_coverage: Option<TargetCoverage>,
    pub dependencies: BTreeSet<String>,
    pub parameters: serde_json::Value,
}

impl ActivityDefinition {
    pub fn key(&self) -> Result<String, RuntimeError> {
        self.validate()?;
        Ok(self.work.key()?)
    }

    pub fn validate(&self) -> Result<(), RuntimeError> {
        self.work.validate()?;
        self.subject
            .validate_coverage(self.requested_coverage.as_ref())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        if self.scope_id.trim().is_empty()
            || self.required_capabilities.is_empty()
            || self.dependencies.iter().any(|id| id.trim().is_empty())
            || self.work.selector_sha256
                != self
                    .subject
                    .selector_digest()
                    .map_err(|_| RuntimeError::InvalidDefinition)?
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        // The definition digest also validates the adapter-owned parameter structure.
        self.definition_digest()?;
        Ok(())
    }

    pub fn failure_result(
        &self,
        failure: TargetFailure,
    ) -> Result<Option<TargetResult>, RuntimeError> {
        self.validate()?;
        let Some(target) = self.subject.target() else {
            return Ok(None);
        };
        let status = match failure {
            TargetFailure::CorruptMetadata { .. } => TargetStatus::CorruptMetadata,
            TargetFailure::Conflicted { .. } => TargetStatus::Conflicted,
            TargetFailure::Cancelled { .. } => TargetStatus::Cancelled,
            TargetFailure::UnsupportedFeature { .. } => TargetStatus::UnsupportedFeature,
            TargetFailure::ResourceLimit { .. }
            | TargetFailure::IoUnavailable
            | TargetFailure::DeadlineExceeded => TargetStatus::Failed,
            _ => TargetStatus::NeedsEvidence,
        };
        let result = TargetResult {
            target_id: target
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            status,
            required_capabilities: self.required_capabilities.clone(),
            coverage: self
                .requested_coverage
                .clone()
                .ok_or(RuntimeError::InvalidDefinition)?,
            evidence_ids: BTreeSet::new(),
            error: Some(failure),
        };
        result.validate().map_err(|_| RuntimeError::InvalidOutput)?;
        Ok(Some(result))
    }

    pub fn definition_digest(&self) -> Result<String, RuntimeError> {
        Ok(identity_digest("structure-activity-definition-v1", self)?)
    }
}

pub fn source_scope_id(request: &StructureRequest) -> Result<String, RuntimeError> {
    let captures = request
        .source_scope
        .iter()
        .map(|source| identity_digest("source-capture-v1", source))
        .collect::<Result<BTreeSet<_>, _>>()?;
    Ok(canonical_identity("structure-source-scope-v1", &captures)?)
}

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("processing capability publication failed: {0}")]
    ProcessingPublication(transport::CommandError),
    #[error(transparent)]
    Lineage(#[from] crate::evidence_lineage::LineagePublicationError),
    #[error(transparent)]
    AnalysisProfile(#[from] super::goal_requirements::AnalysisProfileError),
    #[error(transparent)]
    Identity(#[from] CanonicalIdentityError),
    #[error(transparent)]
    Work(#[from] domain::structure::OperationModelError),
    #[error(transparent)]
    Frontier(#[from] super::frontier::FrontierError),
    #[error(transparent)]
    Database(persistence_sqlite::DbError),
    #[error(transparent)]
    RunStorage(#[from] persistence_sqlite::repositories::structure_run_repo::RunRepoError),
    #[error(transparent)]
    ReceiptStorage(
        #[from] persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptError,
    ),
    #[error(transparent)]
    Resources(#[from] super::run_resources::RunResourceError),
    #[error(transparent)]
    AnalysisStorage(#[from] persistence_source::analysis_results::AnalysisResultError),
    #[error("runtime activity definition is invalid")]
    InvalidDefinition,
    #[error("runtime registration is invalid")]
    InvalidRegistration,
    #[error("runtime registration already exists")]
    DuplicateRegistration,
    #[error("runtime operation is not registered")]
    MissingOperation,
    #[error("runtime activity definition conflicts with a stable work key")]
    ConflictingWork,
    #[error("runtime activity dependency is missing")]
    MissingDependency,
    #[error("runtime activity graph contains a cycle")]
    DependencyCycle,
    #[error("runtime bound was exceeded")]
    Capacity,
    #[error("runtime state update lost its execution owner")]
    LostOwner,
    #[error("runtime operation output is invalid")]
    InvalidOutput,
    #[error("runtime execution failed")]
    Target(TargetFailure),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<persistence_sqlite::DbError> for RuntimeError {
    fn from(error: persistence_sqlite::DbError) -> Self {
        match error {
            persistence_sqlite::DbError::SourceDependencyLimit {
                resource,
                required,
                limit,
            } => Self::Target(TargetFailure::ResourceLimit {
                resource,
                required,
                limit,
            }),
            error => Self::Database(error),
        }
    }
}
