use super::super::{
    native_discovery::NativeInputBinding, ActivityDefinition, ActivityOutput, ExecutionContext,
    NativeActivityResult, RuntimeError,
};

pub(super) fn execute(
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<ActivityOutput, RuntimeError> {
    let input: NativeInputBinding = serde_json::from_value(activity.parameters.clone())
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    if activity.subject.source() != Some(&input.capture)
        || activity.work.input_capability_versions
            != std::collections::BTreeSet::from([input.capability.id.clone()])
        || input.capability.revision != input.capture.source.revision
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    if !context.request.source_scope.contains(&input.capture) {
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
    }
    context.require_running_activity(&context.connection, activity)?;
    let result = super::published_query::query(
        &context.connection,
        context.case_root,
        &input.capture,
        context.cancel,
    )?;
    let scope = source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(
        context.case_root,
        &result.capture.source,
    )
    .map_err(super::super::proof_state::classify)?;
    let output = context.native_snapshot(
        activity,
        scope,
        NativeActivityResult::PublishedCatalog(result),
    )?;
    context.require_running_activity(&context.connection, activity)?;
    Ok(output)
}
