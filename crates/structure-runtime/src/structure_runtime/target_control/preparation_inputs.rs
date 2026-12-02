use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{canonical_identity, StructureInputRef, StructureSubmission};

use super::{
    super::{ActivityDag, RuntimeError},
    TargetConsumers,
};

pub(super) fn required_inputs(
    root: &str,
    submission: &StructureSubmission,
    sources: &BTreeMap<String, BTreeSet<String>>,
    aliases: &BTreeMap<String, String>,
    dag: &ActivityDag,
    consumers: &TargetConsumers,
) -> Result<BTreeSet<String>, RuntimeError> {
    let authorized = submission
        .inputs
        .iter()
        .map(|input| input.source_id().to_owned())
        .collect::<BTreeSet<_>>();
    let mut inputs = BTreeSet::new();
    for input in &submission.inputs {
        let id = match input {
            StructureInputRef::Registered { capture } => {
                canonical_identity("source-capture-v1", capture)?
            }
            input => input
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
        };
        if id == root || aliases.get(&id).is_some_and(|alias| alias == root) {
            inputs.insert(input.source_id().into());
        }
    }
    let roots = consumers.target_roots(root)?;
    for key in super::demand::closure(dag, consumers, roots.clone())? {
        inputs.extend(sources.get(&key).into_iter().flatten().cloned());
        if let Some(target) = dag
            .get(&key)
            .and_then(|definition| definition.subject.target())
        {
            for input in &submission.inputs {
                if let StructureInputRef::Registered { capture } = input {
                    if target.view_id() == canonical_identity("registered-source-view-v1", capture)?
                        || target.view_id() == canonical_identity("native-source-view-v1", capture)?
                    {
                        inputs.insert(input.source_id().into());
                    }
                }
            }
        }
    }
    inputs = inputs.intersection(&authorized).cloned().collect();
    if inputs.is_empty() && roots.is_empty() {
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
                        inputs.insert(input.source_id().into());
                    }
                }
            }
            if inputs.is_empty() {
                // An undiscovered structure still requires its original member inputs.
                inputs = authorized;
            }
        }
    }
    Ok(inputs)
}
