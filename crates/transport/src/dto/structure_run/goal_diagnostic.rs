mod values;
pub use values::{
    StructureGoalCancellationScopeDto, StructureGoalCapabilityDto, StructureGoalConflictReasonDto,
    StructureGoalEvidenceRequirementDto, StructureGoalMetadataFailureDto, StructureGoalPlatformDto,
    StructureGoalProducerDto, StructureGoalResourceKindDto,
};

use serde::{Deserialize, Serialize};

use super::validation::{self, DtoResult, StructureRunDtoError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureGoalDiagnosticDto {
    MissingProducer {
        producer_id: StructureGoalProducerDto,
    },
    UnsupportedPlatform {
        platform: StructureGoalPlatformDto,
    },
    UnsupportedScope,
    UnsupportedGoal,
    IncompleteOutput,
    Target {
        failure: StructureGoalTargetDiagnosticDto,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureGoalTargetDiagnosticDto {
    MissingCapabilities {
        capabilities: std::collections::BTreeSet<StructureGoalCapabilityDto>,
    },
    MissingEvidence {
        requirement: StructureGoalEvidenceRequirementDto,
    },
    UnsupportedFeature {
        capability: StructureGoalCapabilityDto,
    },
    CorruptMetadata {
        reason: StructureGoalMetadataFailureDto,
    },
    Conflicted {
        reason: StructureGoalConflictReasonDto,
    },
    Cancelled {
        scope: StructureGoalCancellationScopeDto,
    },
    ResourceLimit {
        resource: StructureGoalResourceKindDto,
        #[serde(deserialize_with = "super::wire::decimal")]
        required: String,
        #[serde(deserialize_with = "super::wire::decimal")]
        limit: String,
    },
    IoUnavailable,
    DeadlineExceeded,
    RequiredDependencyFailed,
}

impl StructureGoalDiagnosticDto {
    pub fn validate(&self) -> DtoResult {
        if let Self::Target { failure } = self {
            match failure {
                StructureGoalTargetDiagnosticDto::MissingCapabilities { capabilities }
                    if capabilities.is_empty() =>
                {
                    return Err(StructureRunDtoError::InvalidActivityOutcome)
                }
                StructureGoalTargetDiagnosticDto::ResourceLimit {
                    required, limit, ..
                } if validation::decimal(required, "required")?
                    <= validation::decimal(limit, "limit")? =>
                {
                    return Err(StructureRunDtoError::InvalidActivityOutcome);
                }
                _ => {}
            }
        }
        Ok(())
    }
}
