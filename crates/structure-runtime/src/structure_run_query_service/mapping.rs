use crate::structure_runtime::ActivityDefinition;
use domain::structure::{ActivityState, RunOwner, RunState, TargetResult, TargetStatus};
use persistence_sqlite::repositories::structure_run_repo::{RunActivity, RunEvent, RunEventRecord};
use rusqlite::Connection;
use transport::dto::{
    StructureActivityDto, StructureActivityStateDto, StructureGoalMetadataDto,
    StructureGoalSupportDto, StructureRunEventDto, StructureRunEventPayloadDto,
    StructureRunStateDto, StructureTargetDto, StructureTargetStatusDto,
};

use super::{bootstrap_activity, Result, StructureRunQueryError};

pub fn run_state(state: RunState) -> StructureRunStateDto {
    match state {
        RunState::Queued => StructureRunStateDto::Queued,
        RunState::Running => StructureRunStateDto::Running,
        RunState::Succeeded => StructureRunStateDto::Succeeded,
        RunState::Partial => StructureRunStateDto::Partial,
        RunState::Failed => StructureRunStateDto::Failed,
        RunState::Cancelled => StructureRunStateDto::Cancelled,
        RunState::Interrupted => StructureRunStateDto::Interrupted,
    }
}

pub(super) fn activity_state(state: ActivityState) -> StructureActivityStateDto {
    match state {
        ActivityState::Pending => StructureActivityStateDto::Pending,
        ActivityState::Ready => StructureActivityStateDto::Ready,
        ActivityState::Admitted => StructureActivityStateDto::Admitted,
        ActivityState::Running => StructureActivityStateDto::Running,
        ActivityState::Succeeded => StructureActivityStateDto::Succeeded,
        ActivityState::Failed => StructureActivityStateDto::Failed,
        ActivityState::Blocked => StructureActivityStateDto::Blocked,
        ActivityState::Cancelled => StructureActivityStateDto::Cancelled,
    }
}

pub(super) fn target(
    connection: &Connection,
    owner: &RunOwner,
    high_water: u64,
    result: TargetResult,
) -> Result<StructureTargetDto> {
    result
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    let status = target_status(result.status);
    let lineage = super::target_lineage::subjects(connection, owner, high_water, &result)?;
    let value = StructureTargetDto {
        target_id: result.target_id.clone(),
        status,
        coverage_json: json(&result.coverage)?,
        coverage_summary: super::coverage_summary::project(&result.coverage)?,
        lineage_subjects: lineage.targets,
        source_lineage_subjects: lineage.sources,
        result_json: json(&result)?,
    };
    value
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    Ok(value)
}

fn target_status(status: TargetStatus) -> StructureTargetStatusDto {
    match status {
        TargetStatus::Verified => StructureTargetStatusDto::Verified,
        TargetStatus::Partial => StructureTargetStatusDto::Partial,
        TargetStatus::NeedsEvidence => StructureTargetStatusDto::NeedsEvidence,
        TargetStatus::UnsupportedFeature => StructureTargetStatusDto::UnsupportedFeature,
        TargetStatus::CorruptMetadata => StructureTargetStatusDto::CorruptMetadata,
        TargetStatus::Conflicted => StructureTargetStatusDto::Conflicted,
        TargetStatus::Failed => StructureTargetStatusDto::Failed,
        TargetStatus::Cancelled => StructureTargetStatusDto::Cancelled,
    }
}

pub(super) fn activity(
    connection: &Connection,
    owner: &RunOwner,
    high_water: u64,
    value: RunActivity,
) -> Result<StructureActivityDto> {
    match value.registration.definition.get("kind") {
        None => standard_activity(value),
        Some(serde_json::Value::String(kind)) if kind == "source_bootstrap" => {
            bootstrap_activity::project(connection, owner, high_water, value)
        }
        Some(_) => Err(StructureRunQueryError::InvalidStoredRecord),
    }
}

fn standard_activity(value: RunActivity) -> Result<StructureActivityDto> {
    let record = &value.registration.activity;
    let definition: ActivityDefinition =
        serde_json::from_value(value.registration.definition.clone())
            .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    let work_key = definition
        .key()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    let digest = definition
        .definition_digest()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    let target_id = definition
        .subject
        .identity()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    if work_key != record.work_key
        || digest != record.definition_sha256
        || target_id != record.target_id
        || definition.work.input_capability_versions != record.input_capability_ids
        || definition.dependencies != value.registration.dependencies
    {
        return Err(StructureRunQueryError::InvalidStoredRecord);
    }
    // Adapter parameters and checkpoint payloads may contain host locators.
    // Only the schema-owned, stored planning fields enter the public projection.
    let plan = serde_json::json!({
        "work": definition.work,
        "stage": definition.stage,
        "subject": definition.subject,
        "scopeId": definition.scope_id,
        "requiredCapabilities": definition.required_capabilities,
        "requestedCoverage": definition.requested_coverage,
        "dependencies": definition.dependencies,
    });
    let result = StructureActivityDto {
        work_key: record.work_key.clone(),
        attempt_id: record.attempt_id.clone(),
        target_id: record.target_id.clone(),
        state: activity_state(record.state),
        dependencies: value.registration.dependencies.into_iter().collect(),
        input_capability_ids: record.input_capability_ids.iter().cloned().collect(),
        plan_json: Some(json(&plan)?),
        output_receipt: record.output_receipt.clone(),
        result_json: None,
        error_json: record.failure.as_ref().map(json).transpose()?,
    };
    result
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    Ok(result)
}

pub(super) fn event(run_id: &str, record: RunEventRecord) -> Result<StructureRunEventDto> {
    let event = match record.event {
        RunEvent::StateChanged { state } => StructureRunEventPayloadDto::StateChanged {
            state: run_state(state),
        },
        RunEvent::ActivityRegistered { work_key } => {
            StructureRunEventPayloadDto::ActivityRegistered { work_key }
        }
        RunEvent::ActivityStateChanged {
            work_key, state, ..
        } => StructureRunEventPayloadDto::ActivityStateChanged {
            work_key,
            state: activity_state(state),
        },
        RunEvent::TargetRecorded { target_id } => {
            StructureRunEventPayloadDto::TargetRecorded { target_id }
        }
        RunEvent::GoalResultRecorded {
            consumer_id,
            goal,
            profile_id,
            status,
            error,
        } => StructureRunEventPayloadDto::GoalResultRecorded {
            result: StructureGoalMetadataDto {
                consumer_id,
                goal: goal_name(goal)?,
                profile_id,
                status: target_status(status),
                error_json: error.as_ref().map(json).transpose()?,
                diagnostic: error
                    .as_ref()
                    .map(super::goal_diagnostic::project)
                    .transpose()
                    .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?,
            },
        },
        RunEvent::GoalSupportRecorded {
            consumer_id,
            goal,
            profile_id,
            work_key,
            evidence_id,
        } => StructureRunEventPayloadDto::GoalSupportRecorded {
            support: StructureGoalSupportDto {
                consumer_id,
                goal: goal_name(goal)?,
                profile_id,
                work_key,
                evidence_id,
            },
        },
        RunEvent::CheckpointSaved {
            work_key,
            checkpoint_id,
        } => StructureRunEventPayloadDto::CheckpointSaved {
            work_key,
            checkpoint_id,
        },
    };
    let value = StructureRunEventDto {
        run_id: run_id.into(),
        attempt_id: record.attempt_id,
        sequence: record.sequence.to_string(),
        event,
    };
    value
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    Ok(value)
}

fn goal_name(goal: domain::structure::StructureGoal) -> Result<String> {
    let value =
        serde_json::to_value(goal).map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    value
        .as_str()
        .map(str::to_owned)
        .ok_or(StructureRunQueryError::InvalidStoredRecord)
}

pub(super) fn json(value: &impl serde::Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|_| StructureRunQueryError::InvalidStoredRecord)
}
