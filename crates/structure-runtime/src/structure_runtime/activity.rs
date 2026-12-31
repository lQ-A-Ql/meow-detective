use std::collections::BTreeSet;

use domain::structure::canonical_blake3;
use domain::structure::{
    canonical_identity, ActivitySubject, CancellationScope, CanonicalIdentityError, CapabilityKind,
    ConflictReason, EvidenceRequirement, MetadataFailure, ResourceKind, StructureRequest,
    StructureStage, TargetCoverage, TargetFailure, TargetResult, WorkIdentity,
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
    pub(super) fn decode_parameters<'a, T: Deserialize<'a>>(&'a self) -> Result<T, RuntimeError> {
        T::deserialize(&self.parameters).map_err(|_| RuntimeError::InvalidDefinition)
    }

    pub fn key(&self) -> Result<String, RuntimeError> {
        self.validate()?;
        Ok(self.work.key()?)
    }

    pub fn validate(&self) -> Result<(), RuntimeError> {
        self.work.validate()?;
        self.subject
            .validate_coverage(self.requested_coverage.as_ref())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        if let ActivitySubject::InputSet { revision } = &self.subject {
            if revision.purpose != self.work.operation_id
                || revision.policy_version != self.work.policy_version
                || revision.members().iter().any(|member| {
                    !self
                        .work
                        .input_capability_versions
                        .contains(&member.capability_id)
                })
            {
                return Err(RuntimeError::InvalidDefinition);
            }
        }
        if self.scope_id.trim().is_empty()
            || self.required_capabilities.is_empty()
            || self.dependencies.iter().any(|id| id.trim().is_empty())
            || self.work.selector_blake3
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
        let status = super::goal_requirements::failure_status(&failure);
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
        Ok(canonical_blake3("structure-activity-definition-v1", self)?)
    }
}

pub fn source_scope_id(request: &StructureRequest) -> Result<String, RuntimeError> {
    let captures = request
        .source_scope
        .iter()
        .map(|source| canonical_blake3("source-capture-v1", source))
        .collect::<Result<BTreeSet<_>, _>>()?;
    Ok(canonical_identity("structure-source-scope-v1", &captures)?)
}

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("processing capability publication failed: {0}")]
    ProcessingPublication(#[from] import_core::processing::ProcessingPublicationError),
    #[error("{0}")]
    Lineage(#[from] evidence_lineage::LineagePublicationError),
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
    RunStorage(#[from] persistence_sqlite::repositories::RunRepoError),
    #[error(transparent)]
    ReceiptStorage(#[from] persistence_sqlite::repositories::StructureReceiptError),
    #[error("{0}")]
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
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

impl From<persistence_sqlite::DbError> for RuntimeError {
    fn from(error: persistence_sqlite::DbError) -> Self {
        match error {
            persistence_sqlite::DbError::SourceDependencyLimit {
                resource,
                required,
                limit,
            } => Self::resource_limit(resource, required, limit),
            error => Self::Database(error),
        }
    }
}

impl From<serde_json::Error> for RuntimeError {
    fn from(_: serde_json::Error) -> Self {
        Self::InvalidOutput
    }
}

impl RuntimeError {
    pub(super) fn missing(requirement: EvidenceRequirement) -> Self {
        Self::Target(TargetFailure::MissingEvidence { requirement })
    }

    pub(super) fn missing_capability(capability: CapabilityKind) -> Self {
        Self::Target(TargetFailure::MissingCapabilities {
            capabilities: BTreeSet::from([capability]),
        })
    }

    pub(super) fn unsupported(capability: CapabilityKind) -> Self {
        Self::Target(TargetFailure::UnsupportedFeature { capability })
    }

    pub(super) fn conflicted(reason: ConflictReason) -> Self {
        Self::Target(TargetFailure::Conflicted { reason })
    }

    pub(super) fn corrupt(reason: MetadataFailure) -> Self {
        Self::Target(TargetFailure::CorruptMetadata { reason })
    }

    pub(super) fn cancelled(scope: CancellationScope) -> Self {
        Self::Target(TargetFailure::Cancelled { scope })
    }

    pub(super) fn resource_limit(resource: ResourceKind, required: u64, limit: u64) -> Self {
        Self::Target(TargetFailure::ResourceLimit {
            resource,
            required,
            limit,
        })
    }
}
