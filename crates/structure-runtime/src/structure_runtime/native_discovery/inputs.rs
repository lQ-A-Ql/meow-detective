use std::{collections::BTreeMap, sync::Arc};

use evidence_access::source_runtime::CollectionInput;

use super::super::{ActivityDefinition, ExecutionContext, RuntimeError};
use super::{NativeInputBinding, NativePlanReference, NativeStoragePlan};

pub(super) fn distinct_inputs<'a>(
    plan: &'a NativeStoragePlan,
) -> Result<Vec<&'a CollectionInput>, RuntimeError> {
    let mut seen = BTreeMap::new();
    let mut inputs = Vec::new();
    let mut add = |content: &'a CollectionInput| {
        match seen.insert(content.source_path(), content) {
            Some(previous) if previous != content => return Err(RuntimeError::InvalidDefinition),
            Some(_) => {}
            None => {
                content
                    .validate()
                    .map_err(super::validation::content_error)?;
                inputs.push(content);
            }
        }
        Ok(())
    };
    match plan {
        NativeStoragePlan::Md(plan) => plan.source_content.iter().try_for_each(add)?,
        NativeStoragePlan::Lvm(plan) => plan.sources.iter().try_for_each(|pv| add(&pv.content))?,
        NativeStoragePlan::Btrfs(plan) => plan.members.iter().try_for_each(|m| add(&m.content))?,
    }
    if inputs.is_empty() {
        return Err(RuntimeError::InvalidDefinition);
    }
    Ok(inputs)
}

pub(super) fn bind_plans(
    plans: impl Iterator<Item = NativeStoragePlan>,
    inputs: &[Arc<super::PreparedInput>],
) -> Result<Vec<NativePlanReference>, RuntimeError> {
    let mut by_path = BTreeMap::new();
    for input in inputs {
        let path = input.frozen.identity().source_path();
        if by_path.insert(path, input).is_some() {
            return Err(RuntimeError::InvalidDefinition);
        }
    }
    plans
        .map(|plan| {
            let mut parents = Vec::new();
            for content in distinct_inputs(&plan)? {
                let input = by_path
                    .get(content.source_path())
                    .filter(|input| input.frozen.identity() == content)
                    .ok_or(RuntimeError::InvalidDefinition)?;
                parents.push(input.binding.clone());
            }
            Ok(NativePlanReference {
                fingerprint: plan.fingerprint()?,
                plan,
                parents,
            })
        })
        .collect()
}

pub(super) fn validate_plan_parents(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    reference: &NativePlanReference,
) -> Result<(), RuntimeError> {
    let inputs = distinct_inputs(&reference.plan)?;
    if reference.fingerprint != reference.plan.fingerprint()?
        || inputs.len() != reference.parents.len()
    {
        return Err(RuntimeError::InvalidOutput);
    }
    for (parent, content) in reference.parents.iter().zip(inputs) {
        super::validation::current_capture(connection, &parent.capture)?;
        content
            .validate_revision(connection, &parent.capture.source)
            .map_err(super::validation::content_error)?;
    }
    Ok(())
}

pub(super) fn validate_proofs(
    inputs: &[NativeInputBinding],
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<(), RuntimeError> {
    super::validation::bindings(inputs, &activity.work.input_capability_versions)?;
    for input in inputs {
        let proof = context
            .input_proofs
            .get(&input.capability.id)
            .ok_or(RuntimeError::InvalidDefinition)?;
        proof
            .validate()
            .map_err(super::super::proof_state::classify)?;
        if proof.source_revision() != &input.capture.source {
            return Err(RuntimeError::InvalidDefinition);
        }
        super::validation::current_capture(&context.connection, &input.capture)?;
    }
    Ok(())
}
