use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{canonical_identity, RunOwner, StructureInputRef, StructureSubmission};
use persistence_sqlite::repositories::{
    structure_run_control_repo::RunAttemptSelection, structure_run_repo::StructureRunRepo,
};

use persistence_sqlite::CaseReadAccess;

use super::super::RuntimeError;

pub(super) fn input_consumer_id(input: &StructureInputRef) -> Result<String, RuntimeError> {
    match input {
        StructureInputRef::Registered { capture } => {
            Ok(canonical_identity("source-capture-v1", capture)?)
        }
        input => input
            .identity()
            .map_err(|_| RuntimeError::InvalidDefinition),
    }
}

fn original_inputs(
    submission: &StructureSubmission,
    aliases: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, BTreeSet<String>>, RuntimeError> {
    let mut inputs = BTreeMap::<String, BTreeSet<String>>::new();
    let mut views = BTreeMap::new();
    for input in &submission.inputs {
        let id = input_consumer_id(input)?;
        let source = input.source_id();
        if let Some(alias) = aliases.get(&id) {
            inputs
                .entry(alias.clone())
                .or_default()
                .insert(source.into());
        }
        inputs.entry(id).or_default().insert(source.into());
        if let StructureInputRef::Registered { capture } = input {
            for kind in ["registered-source-view-v1", "native-source-view-v1"] {
                views.insert(canonical_identity(kind, capture)?, source);
            }
        }
    }
    for target in &submission.targets {
        if let Some(source) = views.get(target.view_id()) {
            let id = target
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?;
            inputs.entry(id).or_default().insert((*source).into());
        }
    }
    Ok(inputs)
}

pub(super) fn bootstrap_consumers(
    connection: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    previous: Option<&RunOwner>,
    submission: &StructureSubmission,
    selection: &RunAttemptSelection,
    aliases: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, BTreeSet<String>>, RuntimeError> {
    let mut inputs = BTreeMap::<String, BTreeSet<String>>::new();
    let repository = StructureRunRepo::new(connection);
    let mut by_target = original_inputs(submission, aliases)?;
    for attempt in std::iter::once(owner).chain(previous) {
        for (target, sources) in repository.target_input_sources(attempt, &selection.target_ids)? {
            by_target.entry(target).or_default().extend(sources);
        }
    }
    for target in &selection.target_ids {
        let sources = match by_target.get(target) {
            Some(sources) => sources,
            None if submission.targets.is_empty() => continue,
            None => &selection.input_source_ids,
        };
        for source in sources.intersection(&selection.input_source_ids) {
            inputs
                .entry(source.clone())
                .or_default()
                .insert(target.clone());
        }
    }
    Ok(inputs)
}
