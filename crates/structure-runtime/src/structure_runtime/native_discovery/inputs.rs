use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use evidence_access::source_runtime::collection_input::CollectionInput;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;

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

pub(super) fn bind_plan(
    plan: NativeStoragePlan,
    inputs: &[super::PreparedInput],
) -> Result<NativePlanReference, RuntimeError> {
    let mut parents = Vec::new();
    let mut seen = BTreeSet::new();
    for content in plan_contents(&plan) {
        if !seen.insert((
            content.source_path().to_owned(),
            content.source_kind().to_string(),
        )) {
            continue;
        }
        let matching = inputs
            .iter()
            .filter(|input| input.frozen.identity() == content)
            .collect::<Vec<_>>();
        let [input] = matching.as_slice() else {
            return Err(RuntimeError::InvalidDefinition);
        };
        parents.push(input.binding.clone());
    }
    Ok(NativePlanReference {
        fingerprint: plan.fingerprint()?,
        import_set_id: inputs[0].import_set_id.clone(),
        plan,
        parents,
    })
}

pub(super) fn validate_plan_parents(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    reference: &NativePlanReference,
) -> Result<(), RuntimeError> {
    super::collection_scope::require_same(connection, &reference.parents)?;
    if super::collection_scope::import_set(connection, &reference.parents[0].capture)?
        != reference.import_set_id
    {
        return Err(RuntimeError::InvalidOutput);
    }
    if reference.fingerprint != reference.plan.fingerprint()? {
        return Err(RuntimeError::InvalidOutput);
    }
    let mut expected = BTreeMap::new();
    for content in plan_contents(&reference.plan) {
        expected.insert(
            (
                content.source_path().to_owned(),
                content.source_kind().to_string(),
            ),
            content,
        );
    }
    if expected.len() != reference.parents.len() {
        return Err(RuntimeError::InvalidOutput);
    }
    let sources = DataSourceRepo::new(connection);
    for parent in &reference.parents {
        super::validation::current_capture(connection, &parent.capture)?;
        let id = domain::DataSourceId(parent.capture.source.source_id.clone());
        let path = sources.source_path(&id)?;
        let kind = sources.source_kind(&id)?;
        let path = Path::new(&path).canonicalize()?;
        let content = expected
            .remove(&(
                path.to_str()
                    .ok_or(RuntimeError::InvalidDefinition)?
                    .to_owned(),
                kind.to_string(),
            ))
            .ok_or(RuntimeError::InvalidOutput)?;
        content
            .validate_revision(connection, &parent.capture.source)
            .map_err(identity_error)?;
    }
    Ok(())
}

pub(super) fn identity_error(
    error: evidence_access::source_runtime::content::ContentError,
) -> RuntimeError {
    use evidence_access::source_runtime::content::ContentError;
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
