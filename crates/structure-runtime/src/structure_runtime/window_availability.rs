use std::collections::BTreeMap;

use domain::structure::{
    ActivityState, RunOwner, SourceRevisionRef, StructureGoalFailure, TargetFailure, TargetStatus,
};
use persistence_sqlite::repositories::RunActivity;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunRepo;

use source_kernel::source_runtime::SourcePublicationGuard;

use super::{ActivityDefinition, RuntimeError, RuntimeReport, RuntimeStart};

pub(super) fn refresh(
    start: &mut RuntimeStart<'_>,
    guards: &mut BTreeMap<(usize, Option<usize>), SourcePublicationGuard>,
    report: &mut RuntimeReport,
) -> Result<(), RuntimeError> {
    let mut failures = Vec::new();
    let mut retired = Vec::new();
    for (id, guard) in guards.iter() {
        if let Err(error) = guard.validate() {
            let failure =
                super::proof_state::proof_failure(&error).ok_or(RuntimeError::Io(error))?;
            failures.push((guard.source().clone(), failure));
            retired.push(*id);
        }
    }
    if failures.is_empty() {
        return Ok(());
    }
    let mut cursor = None;
    loop {
        let page = StructureRunRepo::new(&*start.connection).list_activities(
            &start.owner.key,
            &start.owner.attempt_id,
            RunPageRequest {
                limit: start.request.resource_policy.page_rows.min(512) as u16,
                max_bytes: start
                    .request
                    .resource_policy
                    .page_bytes
                    .min(4 * 1024 * 1024) as u32,
                cursor,
            },
        )?;
        mark_page(start, report, page.entries, &failures)?;
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    for id in retired {
        guards.remove(&id);
    }
    Ok(())
}

fn mark_page(
    start: &mut RuntimeStart<'_>,
    report: &mut RuntimeReport,
    entries: Vec<RunActivity>,
    failures: &[(SourceRevisionRef, TargetFailure)],
) -> Result<(), RuntimeError> {
    let owner = start.owner;
    start
        .connection
        .with_immediate_tx(|transaction| -> Result<(), RuntimeError> {
            let read = persistence_sqlite::CaseReadAccess::read(transaction);
            let repository = StructureRunRepo::new(transaction);
            let read_repository = StructureRunRepo::new(&read);
            let receipts = StructureReceiptRepo::new(&read);
            for entry in entries {
                let activity = entry.registration.activity;
                if activity.state != ActivityState::Succeeded
                    || entry.registration.definition.get("kind").is_some()
                {
                    continue;
                }
                let id = activity
                    .output_receipt
                    .as_deref()
                    .ok_or(RuntimeError::InvalidOutput)?;
                let receipt = receipts
                    .get_for_run(owner, id)?
                    .ok_or(RuntimeError::InvalidOutput)?;
                let Some((_, failure)) = failures.iter().find(|(source, _)| {
                    receipt.source_revision() == source
                        || receipt.dependency_revisions().contains(source)
                }) else {
                    continue;
                };
                let definition: ActivityDefinition =
                    serde_json::from_value(entry.registration.definition)
                        .map_err(|_| RuntimeError::InvalidDefinition)?;
                let mut failure = if dependency_failed(
                    &read_repository,
                    &receipts,
                    owner,
                    &definition,
                    failures,
                )? {
                    TargetFailure::RequiredDependencyFailed
                } else {
                    failure.clone()
                };
                if let Some(prior) = repository.activity_unavailability(
                    &owner.key,
                    &owner.attempt_id,
                    &activity.work_key,
                )? {
                    failure = prior;
                }
                repository.record_activity_unavailability_in_transaction(
                    owner,
                    &activity.work_key,
                    &failure,
                )?;
                update_target_failure(report, &definition, &failure)?;
                for goal in report.goal_results.iter_mut().filter(|goal| {
                    goal.work_keys.contains(&activity.work_key)
                        && goal.status != TargetStatus::Cancelled
                }) {
                    goal.evidence_ids.remove(id);
                    if goal.error.is_none() {
                        goal.error = Some(StructureGoalFailure::Target {
                            failure: failure.clone(),
                        });
                    }
                    goal.status = if goal.evidence_ids.is_empty() {
                        super::goal_requirements::failure_status(&failure)
                    } else {
                        TargetStatus::Partial
                    };
                }
                report
                    .unavailable_activities
                    .insert(activity.work_key, failure);
            }
            Ok(())
        })
}

fn update_target_failure(
    report: &mut RuntimeReport,
    definition: &ActivityDefinition,
    failure: &TargetFailure,
) -> Result<(), RuntimeError> {
    let Some(target) = definition.failure_result(failure.clone())? else {
        return Ok(());
    };
    match report
        .target_results
        .iter_mut()
        .find(|prior| prior.target_id == target.target_id)
    {
        Some(prior)
            if prior.error.is_none()
                || (prior.error == Some(TargetFailure::RequiredDependencyFailed)
                    && *failure != TargetFailure::RequiredDependencyFailed) =>
        {
            *prior = target
        }
        None => report.target_results.push(target),
        _ => {}
    }
    Ok(())
}

fn dependency_failed(
    repository: &StructureRunRepo<'_>,
    receipts: &StructureReceiptRepo<'_>,
    owner: &RunOwner,
    definition: &ActivityDefinition,
    failures: &[(SourceRevisionRef, TargetFailure)],
) -> Result<bool, RuntimeError> {
    for id in &definition.work.input_capability_versions {
        let Some(producer) = repository.capability_producer(&owner.key, &owner.attempt_id, id)?
        else {
            continue;
        };
        let receipt = receipts
            .get_for_run(owner, &producer.checkpoint_id)?
            .ok_or(RuntimeError::InvalidOutput)?;
        if failures.iter().any(|(source, _)| {
            receipt.source_revision() == source || receipt.dependency_revisions().contains(source)
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}
