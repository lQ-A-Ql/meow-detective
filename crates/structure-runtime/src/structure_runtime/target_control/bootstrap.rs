use std::collections::BTreeSet;

use domain::structure::{
    RunOwner, StructureBootstrapResult, StructureInputRef, StructureSubmission, TargetCoverage,
    TargetFailure, TargetResult, TargetStatus,
};
use persistence_sqlite::repositories::{
    structure_run_control_repo::StructureRunControlRepo,
    structure_run_input_repo::StructureRunInputRepo,
};

use persistence_sqlite::CaseReadAccess;

use super::{super::RuntimeError, TargetControlError};

/// Converts actual failed required bootstrap work into unresolved selected target results.
/// Source/input failures remain in their original input records and never create captures.
pub fn bootstrap_failed_targets(
    connection: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    submission: &StructureSubmission,
) -> Result<Vec<TargetResult>, RuntimeError> {
    if submission.targets.is_empty() {
        return Ok(Vec::new());
    }
    let controls = StructureRunControlRepo::new(connection);
    let required = controls
        .required_input_source_ids(owner)
        .map_err(TargetControlError::from)?;
    let inputs = StructureRunInputRepo::new(connection);
    let mut required_failed = false;
    for input in &submission.inputs {
        let StructureInputRef::Intake { intake } = input else {
            continue;
        };
        if !required.contains(&intake.source_id) {
            continue;
        }
        let record = inputs
            .find(owner, &intake.ticket_id)
            .map_err(|error| RuntimeError::Io(std::io::Error::other(error)))?;
        if let Some(record) = record {
            required_failed |= matches!(record.result, StructureBootstrapResult::Failed { .. });
        }
    }
    if !required_failed {
        return Ok(Vec::new());
    }
    let selected = controls
        .selected_target_ids(owner)
        .map_err(TargetControlError::from)?;
    submission
        .targets
        .iter()
        .filter(|target| target.identity().is_ok_and(|id| selected.contains(&id)))
        .map(|target| {
            let result = TargetResult {
                target_id: target
                    .identity()
                    .map_err(|_| RuntimeError::InvalidDefinition)?,
                status: TargetStatus::NeedsEvidence,
                required_capabilities: BTreeSet::from([super::results::required_capability(
                    target,
                )]),
                coverage: TargetCoverage::Unresolved(target.clone()),
                evidence_ids: BTreeSet::new(),
                error: Some(TargetFailure::RequiredDependencyFailed),
            };
            result.validate().map_err(|_| RuntimeError::InvalidOutput)?;
            Ok(result)
        })
        .collect()
}
