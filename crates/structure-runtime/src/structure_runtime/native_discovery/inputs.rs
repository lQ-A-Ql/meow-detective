use std::collections::BTreeSet;

use evidence_access::source_runtime::CollectionInput;

use super::super::{ActivityDefinition, ExecutionContext, RuntimeError};
use super::{NativeInputBinding, NativePlanReference, NativeStoragePlan};

pub(super) fn plan_contents(plan: &NativeStoragePlan) -> Vec<&CollectionInput> {
    match plan {
        NativeStoragePlan::Md(plan) => plan.source_content.iter().collect(),
        NativeStoragePlan::Lvm(plan) => plan.sources.iter().map(|source| &source.content).collect(),
        NativeStoragePlan::Btrfs(plan) => {
            plan.members.iter().map(|member| &member.content).collect()
        }
    }
}

pub(super) fn distinct_inputs(
    plan: &NativeStoragePlan,
) -> Result<Vec<&CollectionInput>, RuntimeError> {
    let mut seen = BTreeSet::new();
    let mut inputs = Vec::new();
    for content in plan_contents(plan) {
        if seen.insert(content.identity_blake3().map_err(identity_error)?) {
            inputs.push(content);
        }
    }
    if inputs.is_empty() {
        return Err(RuntimeError::InvalidDefinition);
    }
    Ok(inputs)
}

pub(super) fn bind_plan(
    plan: NativeStoragePlan,
    inputs: &[super::PreparedInput],
) -> Result<NativePlanReference, RuntimeError> {
    let mut parents = Vec::new();
    for content in distinct_inputs(&plan)? {
        let mut matching = inputs
            .iter()
            .filter(|input| input.frozen.identity() == content);
        let input = matching.next().ok_or(RuntimeError::InvalidDefinition)?;
        if matching.next().is_some() {
            return Err(RuntimeError::InvalidDefinition);
        }
        parents.push(input.binding.clone());
    }
    Ok(NativePlanReference {
        fingerprint: plan.fingerprint()?,
        plan,
        parents,
    })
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
            .map_err(identity_error)?;
    }
    Ok(())
}

pub(super) fn identity_error(error: evidence_access::source_runtime::ContentError) -> RuntimeError {
    use evidence_access::source_runtime::ContentError;
    match error {
        ContentError::Changed | ContentError::InvalidIdentity => super::validation::conflict(),
        error => super::validation::collection_error(error.into()),
    }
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
