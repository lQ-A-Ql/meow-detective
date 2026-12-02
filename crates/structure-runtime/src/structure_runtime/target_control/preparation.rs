use std::collections::BTreeSet;

use domain::structure::{RunOwner, StructureInputRef, StructureSubmission};
use persistence_sqlite::repositories::{
    structure_run_control_repo::{RunAttemptSelection, RunControlScope, StructureRunControlRepo},
    structure_run_repo::StructureRunRepo,
};
use rusqlite::Connection;

use super::{
    super::{ActivityDag, RuntimeError},
    history::RetryHistory,
    TargetConsumers, TargetControlError,
};

/// Resolves immutable target roots and necessary original inputs without opening evidence.
pub fn prepare_attempt_selection(
    connection: &Connection,
    owner: &RunOwner,
    submission: &StructureSubmission,
) -> Result<RunAttemptSelection, RuntimeError> {
    submission
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let repository = StructureRunControlRepo::new(connection);
    let snapshot = repository
        .snapshot(owner)
        .map_err(TargetControlError::from)?;
    let run = StructureRunRepo::new(connection)
        .get(&owner.key)?
        .ok_or(RuntimeError::LostOwner)?;
    if run.registration.owner != *owner
        || run.registration.request.request_sha256
            != submission
                .fingerprint()
                .map_err(|_| RuntimeError::InvalidDefinition)?
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    if let Some(selection) = repository
        .attempt_selection(owner)
        .map_err(TargetControlError::from)?
    {
        return Ok(selection);
    }
    let mut consumers = TargetConsumers::for_submission(submission)?;
    let Some(previous) = snapshot.retry_from else {
        return Ok(RunAttemptSelection {
            target_ids: consumers.targets().clone(),
            input_source_ids: submission
                .inputs
                .iter()
                .map(|input| input.source_id().into())
                .collect(),
            work_keys: BTreeSet::new(),
        });
    };
    let aliases = repository
        .bootstrap_aliases(owner)
        .map_err(TargetControlError::from)?;
    let history = RetryHistory::load(
        connection,
        &previous,
        submission.resource_policy.active_work_items as usize,
        &mut consumers,
    )?;
    let mut dag = ActivityDag::new(consumers.limit, consumers.limit * 4)?;
    dag.insert_batch(history.definitions.values().cloned().collect())?;
    if let Some((_, definition)) = dag.definitions().next() {
        consumers.scope_id = definition.scope_id.clone();
        consumers.observe(&dag)?;
    }
    for (key, capabilities) in &history.capabilities {
        consumers.record_capabilities(&dag, key, capabilities)?;
    }
    let roots = retry_roots(
        snapshot.selection.as_ref(),
        &history,
        &dag,
        &consumers,
        &aliases,
    )?;
    let mut inputs = BTreeSet::new();
    for root in &roots {
        for input in &submission.inputs {
            let id = match input {
                StructureInputRef::Registered { capture } => {
                    domain::structure::canonical_identity("source-capture-v1", capture)?
                }
                input => input
                    .identity()
                    .map_err(|_| RuntimeError::InvalidDefinition)?,
            };
            if &id == root || aliases.get(&id) == Some(root) {
                inputs.insert(input.source_id().into());
            }
        }
        inputs.extend(super::preparation_inputs::required_inputs(
            root, submission, &history, &dag, &consumers,
        )?);
    }
    Ok(RunAttemptSelection {
        target_ids: roots,
        input_source_ids: inputs,
        work_keys: BTreeSet::new(),
    })
}

fn retry_roots(
    scope: Option<&RunControlScope>,
    history: &RetryHistory,
    dag: &ActivityDag,
    consumers: &TargetConsumers,
    aliases: &std::collections::BTreeMap<String, String>,
) -> Result<BTreeSet<String>, RuntimeError> {
    let scope = scope.ok_or(RuntimeError::InvalidDefinition)?;
    if let RunControlScope::Targets { target_ids } = scope {
        return Ok(target_ids
            .iter()
            .map(|id| aliases.get(id).unwrap_or(id).clone())
            .collect());
    }
    let empty = BTreeSet::new();
    let plan = super::plan_retry(
        dag,
        consumers,
        scope,
        super::RetryState {
            attempt_state: history.attempt_state,
            targets: &history.targets,
            activities: &history.activities,
            unavailable_work: &history.unavailable,
            incomplete_work: &history.incomplete,
            reusable_work: &empty,
            goal_results: &history.goal_results,
        },
    );
    let mut roots = match plan {
        Ok(plan) => plan.targets,
        Err(TargetControlError::EmptyRetry) => BTreeSet::new(),
        Err(error) => return Err(error.into()),
    };
    roots.extend(
        history
            .selected
            .iter()
            .filter(|id| consumers.requested.contains(*id))
            .cloned(),
    );
    let roots = roots
        .into_iter()
        .map(|id| aliases.get(&id).cloned().unwrap_or(id))
        .collect::<BTreeSet<_>>();
    if roots.is_empty() {
        return Err(TargetControlError::EmptyRetry.into());
    }
    Ok(roots)
}
