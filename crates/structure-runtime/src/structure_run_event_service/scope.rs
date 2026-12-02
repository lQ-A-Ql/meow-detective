use crate::structure_runtime::ActivityDefinition;
use domain::structure::{ActivitySubject, BootstrapActivityDefinition, RunOwner};
use persistence_sqlite::repositories::structure_run_repo::{
    RunEvent, RunRepoError, StructureRunRepo,
};
use transport::dto::StructureRunSignalScopeDto;

use super::StructureRunEventError;

pub(super) fn project(
    repository: &StructureRunRepo<'_>,
    owner: &RunOwner,
    event: &RunEvent,
) -> Result<StructureRunSignalScopeDto, StructureRunEventError> {
    let work_key = match event {
        RunEvent::TargetRecorded { target_id } => {
            return Ok(StructureRunSignalScopeDto::Target {
                target_id: target_id.clone(),
            });
        }
        RunEvent::ActivityRegistered { work_key }
        | RunEvent::ActivityStateChanged { work_key, .. }
        | RunEvent::CheckpointSaved { work_key, .. }
        | RunEvent::GoalSupportRecorded { work_key, .. } => work_key,
        RunEvent::StateChanged { .. } | RunEvent::GoalResultRecorded { .. } => {
            return Ok(StructureRunSignalScopeDto::Run);
        }
    };
    let activity = repository
        .get_activity(&owner.key, &owner.attempt_id, work_key)?
        .ok_or(RunRepoError::NotFound)?;
    let record = activity.registration.activity;
    let definition = activity.registration.definition;
    let (subject_id, target_id) = match definition.get("kind") {
        Some(kind) if kind.as_str() == Some("source_bootstrap") => {
            let definition: BootstrapActivityDefinition = serde_json::from_value(definition)?;
            (definition.input_subject_id, None)
        }
        None => {
            let definition: ActivityDefinition = serde_json::from_value(definition)?;
            let target = matches!(definition.subject, ActivitySubject::Target { .. })
                .then(|| record.target_id.clone());
            (record.target_id.clone(), target)
        }
        _ => return Err(StructureRunEventError::InvalidScope),
    };
    Ok(StructureRunSignalScopeDto::Activity {
        work_key: work_key.clone(),
        subject_id,
        target_id,
    })
}
