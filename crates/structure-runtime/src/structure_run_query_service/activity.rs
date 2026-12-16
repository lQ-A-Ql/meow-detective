use super::{bootstrap_activity, Result, StructureRunQueryError as Error};
use crate::structure_runtime::ActivityDefinition;
use domain::{
    structure::RunOwner,
    structure_query::{ActivityPlan, StandardActivityPlan, StructureActivity},
};
use persistence_sqlite::repositories::structure_run_repo::RunActivity;
use persistence_sqlite::CaseReadAccess;

pub(super) fn project(
    connection: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    high_water: u64,
    value: RunActivity,
) -> Result<StructureActivity> {
    match value.registration.definition.get("kind") {
        None => standard(value),
        Some(serde_json::Value::String(kind)) if kind == "source_bootstrap" => {
            bootstrap_activity::project(connection, owner, high_water, value)
        }
        Some(_) => Err(Error::InvalidStoredRecord),
    }
}

fn standard(value: RunActivity) -> Result<StructureActivity> {
    let record = value.registration.activity;
    let definition: ActivityDefinition = serde_json::from_value(value.registration.definition)
        .map_err(|_| Error::InvalidStoredRecord)?;
    let work_key = definition.key().map_err(|_| Error::InvalidStoredRecord)?;
    let digest = definition
        .definition_digest()
        .map_err(|_| Error::InvalidStoredRecord)?;
    let target_id = definition
        .subject
        .identity()
        .map_err(|_| Error::InvalidStoredRecord)?;
    if work_key != record.work_key
        || digest != record.definition_sha256
        || target_id != record.target_id
        || definition.work.input_capability_versions != record.input_capability_ids
        || definition.dependencies != value.registration.dependencies
    {
        return Err(Error::InvalidStoredRecord);
    }
    Ok(StructureActivity {
        work_key: record.work_key,
        attempt_id: record.attempt_id,
        target_id: record.target_id,
        state: record.state,
        dependencies: value.registration.dependencies.into_iter().collect(),
        input_capability_ids: record.input_capability_ids.into_iter().collect(),
        plan: ActivityPlan::Standard(Box::new(StandardActivityPlan {
            work: definition.work,
            stage: definition.stage,
            subject: definition.subject,
            scope_id: definition.scope_id,
            required_capabilities: definition.required_capabilities,
            requested_coverage: definition.requested_coverage,
        })),
        output_receipt: record.output_receipt,
        result: None,
        error: record.failure,
    })
}
