use domain::structure::{StructureGoalFailure, TargetFailure};
use serde::{de::DeserializeOwned, Serialize};
use transport::dto::{
    StructureGoalDiagnosticDto, StructureGoalTargetDiagnosticDto, StructureRunDtoError,
};

type Result<T> = std::result::Result<T, StructureRunDtoError>;

/// Projects domain values directly; serialized diagnostic JSON is never parsed.
pub fn project(failure: &StructureGoalFailure) -> Result<StructureGoalDiagnosticDto> {
    let diagnostic = match failure {
        StructureGoalFailure::MissingProducer { producer_id } => {
            StructureGoalDiagnosticDto::MissingProducer {
                producer_id: value(producer_id)?,
            }
        }
        StructureGoalFailure::UnsupportedPlatform { platform } => {
            StructureGoalDiagnosticDto::UnsupportedPlatform {
                platform: value(platform)?,
            }
        }
        StructureGoalFailure::UnsupportedScope => StructureGoalDiagnosticDto::UnsupportedScope,
        StructureGoalFailure::UnsupportedGoal => StructureGoalDiagnosticDto::UnsupportedGoal,
        StructureGoalFailure::IncompleteOutput => StructureGoalDiagnosticDto::IncompleteOutput,
        StructureGoalFailure::Target { failure } => StructureGoalDiagnosticDto::Target {
            failure: target(failure)?,
        },
    };
    diagnostic.validate()?;
    Ok(diagnostic)
}

fn target(failure: &TargetFailure) -> Result<StructureGoalTargetDiagnosticDto> {
    Ok(match failure {
        TargetFailure::MissingCapabilities { capabilities } => {
            StructureGoalTargetDiagnosticDto::MissingCapabilities {
                capabilities: capabilities.iter().map(value).collect::<Result<_>>()?,
            }
        }
        TargetFailure::MissingEvidence { requirement } => {
            StructureGoalTargetDiagnosticDto::MissingEvidence {
                requirement: value(requirement)?,
            }
        }
        TargetFailure::UnsupportedFeature { capability } => {
            StructureGoalTargetDiagnosticDto::UnsupportedFeature {
                capability: value(capability)?,
            }
        }
        TargetFailure::CorruptMetadata { reason } => {
            StructureGoalTargetDiagnosticDto::CorruptMetadata {
                reason: value(reason)?,
            }
        }
        TargetFailure::Conflicted { reason } => StructureGoalTargetDiagnosticDto::Conflicted {
            reason: value(reason)?,
        },
        TargetFailure::Cancelled { scope } => StructureGoalTargetDiagnosticDto::Cancelled {
            scope: value(scope)?,
        },
        TargetFailure::ResourceLimit {
            resource,
            required,
            limit,
        } => StructureGoalTargetDiagnosticDto::ResourceLimit {
            resource: value(resource)?,
            required: required.to_string(),
            limit: limit.to_string(),
        },
        TargetFailure::IoUnavailable => StructureGoalTargetDiagnosticDto::IoUnavailable,
        TargetFailure::DeadlineExceeded => StructureGoalTargetDiagnosticDto::DeadlineExceeded,
        TargetFailure::RequiredDependencyFailed => {
            StructureGoalTargetDiagnosticDto::RequiredDependencyFailed
        }
    })
}

fn value<T: Serialize, U: DeserializeOwned>(value: &T) -> Result<U> {
    serde_json::from_value(
        serde_json::to_value(value).map_err(|_| StructureRunDtoError::InvalidActivityOutcome)?,
    )
    .map_err(|_| StructureRunDtoError::InvalidActivityOutcome)
}
