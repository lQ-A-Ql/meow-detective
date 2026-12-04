use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{canonical_identity, RunOwner, StructureInputRef, StructureSubmission};
use persistence_sqlite::repositories::{
    structure_run_control_repo::RunAttemptSelection, structure_run_repo::StructureRunRepo,
};
use rusqlite::Connection;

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

pub(super) fn original_inputs(
    root: &str,
    submission: &StructureSubmission,
    aliases: &BTreeMap<String, String>,
) -> Result<BTreeSet<String>, RuntimeError> {
    let mut inputs = BTreeSet::new();
    for input in &submission.inputs {
        let id = input_consumer_id(input)?;
        if id == root || aliases.get(&id).is_some_and(|alias| alias == root) {
            inputs.insert(input.source_id().to_owned());
        }
    }
    if let Some(target) = submission
        .targets
        .iter()
        .find(|target| target.identity().is_ok_and(|id| id == root))
    {
        for input in &submission.inputs {
            if let StructureInputRef::Registered { capture } = input {
                if target.view_id() == canonical_identity("registered-source-view-v1", capture)?
                    || target.view_id() == canonical_identity("native-source-view-v1", capture)?
                {
                    inputs.insert(input.source_id().to_owned());
                }
            }
        }
    }
    Ok(inputs)
}

pub(super) fn bootstrap_consumers(
    connection: &Connection,
    owner: &RunOwner,
    previous: Option<&RunOwner>,
    submission: &StructureSubmission,
    selection: &RunAttemptSelection,
    aliases: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, BTreeSet<String>>, RuntimeError> {
    let mut inputs = BTreeMap::<String, BTreeSet<String>>::new();
    let repository = StructureRunRepo::new(connection);
    for target in &selection.target_ids {
        let mut sources = original_inputs(target, submission, aliases)?;
        sources.extend(repository.target_input_source_ids(owner, target)?);
        if let Some(previous) = previous {
            sources.extend(repository.target_input_source_ids(previous, target)?);
        }
        if sources.is_empty() && !submission.targets.is_empty() {
            sources = selection.input_source_ids.clone();
        }
        for source in sources {
            if selection.input_source_ids.contains(&source) {
                inputs.entry(source).or_default().insert(target.clone());
            }
        }
    }
    Ok(inputs)
}
