use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{RunOwner, StructureSubmission};
use persistence_sqlite::repositories::RunAttemptSelection;
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunRepo;

use persistence_sqlite::CaseReadAccess;

use super::{super::RuntimeError, TargetConsumers, TargetControlError};

pub(crate) struct PreparedAttemptSelection {
    pub selection: RunAttemptSelection,
    pub input_consumers: BTreeMap<String, BTreeSet<String>>,
}

pub fn prepare_attempt_selection(
    connection: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    submission: &StructureSubmission,
) -> Result<RunAttemptSelection, RuntimeError> {
    let run = crate::structure_run_service::ValidatedRun::load(connection, &owner.key).map_err(
        |error| match error {
            crate::structure_run_service::StructureRunServiceError::Storage(error) => {
                RuntimeError::RunStorage(error)
            }
            _ => RuntimeError::InvalidDefinition,
        },
    )?;
    let fingerprint = submission
        .fingerprint()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    if fingerprint != run.record.registration.request.request_sha256 {
        return Err(RuntimeError::InvalidDefinition);
    }
    Ok(prepare_attempt_selection_for_run(connection, owner, &run)?.selection)
}

pub(crate) fn prepare_attempt_selection_for_run(
    connection: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    run: &crate::structure_run_service::ValidatedRun,
) -> Result<PreparedAttemptSelection, RuntimeError> {
    let submission = &run.submission;
    let repository = StructureRunControlRepo::new(connection);
    let snapshot = repository
        .snapshot(owner)
        .map_err(TargetControlError::from)?;
    if run.record.registration.owner != *owner {
        return Err(RuntimeError::InvalidDefinition);
    }
    let aliases = repository
        .bootstrap_aliases(owner)
        .map_err(TargetControlError::from)?;
    if let Some(selection) = repository
        .attempt_input_selection(owner)
        .map_err(TargetControlError::from)?
    {
        return Ok(PreparedAttemptSelection {
            input_consumers: super::preparation_inputs::bootstrap_consumers(
                connection,
                owner,
                snapshot.retry_from.as_ref(),
                submission,
                &selection,
                &aliases,
            )?,
            selection,
        });
    }
    let consumers = TargetConsumers::for_submission(submission)?;
    let roots = match &snapshot.retry_from {
        Some(previous) => retry_roots(
            connection,
            previous,
            snapshot.selection.as_ref(),
            submission,
            &consumers,
            &aliases,
        )?,
        None => consumers.targets().clone(),
    };
    let authorized = submission
        .inputs
        .iter()
        .map(|input| input.source_id().to_owned())
        .collect::<BTreeSet<_>>();
    let mut selection = RunAttemptSelection {
        target_ids: roots,
        input_source_ids: authorized,
        work_keys: BTreeSet::new(),
    };
    let input_consumers = super::preparation_inputs::bootstrap_consumers(
        connection,
        owner,
        snapshot.retry_from.as_ref(),
        submission,
        &selection,
        &aliases,
    )?;
    selection.input_source_ids = input_consumers.keys().cloned().collect();
    Ok(PreparedAttemptSelection {
        selection,
        input_consumers,
    })
}

fn retry_roots(
    connection: &(impl CaseReadAccess + ?Sized),
    previous: &RunOwner,
    scope: Option<&RunControlScope>,
    submission: &StructureSubmission,
    consumers: &TargetConsumers,
    aliases: &BTreeMap<String, String>,
) -> Result<BTreeSet<String>, RuntimeError> {
    let scope = scope.ok_or(RuntimeError::InvalidDefinition)?;
    if let RunControlScope::Targets { target_ids } = scope {
        return Ok(target_ids
            .iter()
            .map(|id| aliases.get(id).unwrap_or(id).clone())
            .collect());
    }
    let candidates = super::history::retry_candidates(
        connection,
        previous,
        consumers,
        &submission.resource_policy,
    )?;
    let mut roots = candidates
        .intersection(&consumers.requested)
        .map(|target| aliases.get(target).unwrap_or(target).clone())
        .collect::<BTreeSet<_>>();
    if submission.targets.is_empty() && !candidates.is_subset(&consumers.requested) {
        let indirect = candidates
            .difference(&consumers.requested)
            .cloned()
            .collect();
        let sources = StructureRunRepo::new(connection)
            .target_input_sources(previous, &indirect)?
            .into_values()
            .flatten()
            .collect::<BTreeSet<_>>();
        for input in &submission.inputs {
            if sources.contains(input.source_id()) {
                let id = super::preparation_inputs::input_consumer_id(input)?;
                roots.insert(aliases.get(&id).unwrap_or(&id).clone());
            }
        }
    }
    if roots.is_empty() {
        return Err(TargetControlError::EmptyRetry.into());
    }
    Ok(roots)
}
