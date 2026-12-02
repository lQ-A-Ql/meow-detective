use domain::structure::{
    canonical_identity_digest, BootstrapActivityDefinition, RunOwner, StructureBootstrapResult,
};
use serde::Serialize;

use super::{StructureRunInputError, StructureRunInputResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunInputRecord {
    pub sequence: u64,
    pub owner: RunOwner,
    pub work_key: String,
    pub ticket_id: String,
    pub intake_owner_id: String,
    pub activity_event_sequence: u64,
    pub definition: BootstrapActivityDefinition,
    pub result: StructureBootstrapResult,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunInputStatistics {
    pub owner: RunOwner,
    pub registered: u64,
    pub frozen: u64,
    pub observed: u64,
    /// Every Failed bootstrap result, including cancellation.
    pub failed: u64,
    pub cancelled: u64,
    pub unrecorded: u64,
}

pub(super) fn validate_binding(
    owner: &RunOwner,
    definition: &BootstrapActivityDefinition,
    result: &StructureBootstrapResult,
) -> StructureRunInputResult<()> {
    owner.validate()?;
    definition.validate()?;
    result.validate()?;
    if definition.bootstrap.input.case_id != owner.key.case_id
        || result.definition() != &definition.bootstrap
    {
        return Err(StructureRunInputError::Authorization);
    }
    Ok(())
}

pub(super) fn result_digest(result: &StructureBootstrapResult) -> StructureRunInputResult<String> {
    Ok(canonical_identity_digest(
        "structure-run-input-result-v1",
        result,
    )?)
}

pub(super) fn label(value: &str, max_bytes: usize) -> StructureRunInputResult<()> {
    if value.trim().is_empty() || value.len() > max_bytes || value.chars().any(char::is_control) {
        return Err(StructureRunInputError::Authorization);
    }
    Ok(())
}
