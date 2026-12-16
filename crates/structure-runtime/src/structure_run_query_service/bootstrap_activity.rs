use domain::structure::{BootstrapActivityDefinition, RunOwner, StructureBootstrapResult};
use domain::structure_query::{ActivityPlan, StructureActivity};
use persistence_sqlite::repositories::{
    structure_run_input_repo::StructureRunInputRepo, structure_run_repo::RunActivity,
};
use persistence_sqlite::CaseReadAccess;

use super::{Result, StructureRunQueryError};

pub(super) fn project(
    connection: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    high_water: u64,
    value: RunActivity,
) -> Result<StructureActivity> {
    let record = &value.registration.activity;
    let definition: BootstrapActivityDefinition =
        serde_json::from_value(value.registration.definition)
            .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    if definition.key().map_err(invalid)? != record.work_key
        || definition.definition_digest().map_err(invalid)? != record.definition_sha256
        || definition.input_subject_id != record.target_id
        || definition.work.input_capability_versions != record.input_capability_ids
        || definition.dependencies != value.registration.dependencies
    {
        return Err(StructureRunQueryError::InvalidStoredRecord);
    }
    let result = if record.state.is_terminal() {
        let input = StructureRunInputRepo::new(connection)
            .find_by_work(owner, &record.work_key)?
            .ok_or(StructureRunQueryError::InvalidStoredRecord)?;
        if input.activity_event_sequence > high_water || input.definition != definition {
            return Err(StructureRunQueryError::InvalidStoredRecord);
        }
        match &input.result {
            StructureBootstrapResult::Frozen { receipt }
                if record.output_receipt.as_deref() == Some(receipt.id.as_str())
                    && record.failure.is_none() => {}
            StructureBootstrapResult::Observed { receipt }
                if record.output_receipt.as_deref() == Some(receipt.id.as_str())
                    && record.failure.is_none() => {}
            StructureBootstrapResult::Failed { failure, .. }
                if record.failure.as_ref() == Some(failure) && record.output_receipt.is_none() => {}
            _ => return Err(StructureRunQueryError::InvalidStoredRecord),
        }
        Some(input.result)
    } else {
        None
    };
    let projection = StructureActivity {
        work_key: record.work_key.clone(),
        attempt_id: record.attempt_id.clone(),
        target_id: record.target_id.clone(),
        state: record.state,
        dependencies: value.registration.dependencies.into_iter().collect(),
        input_capability_ids: record.input_capability_ids.iter().cloned().collect(),
        plan: ActivityPlan::Bootstrap(Box::new(definition)),
        output_receipt: record.output_receipt.clone(),
        result,
        error: record.failure.clone(),
    };
    Ok(projection)
}

fn invalid(_: domain::structure::BootstrapActivityError) -> StructureRunQueryError {
    StructureRunQueryError::InvalidStoredRecord
}
