use std::sync::Arc;

use domain::structure::StructureAttemptRef;
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisSession;

use super::super::{
    native_discovery::NativeInputBinding, ActivityDefinition, ActivityOutput, ActivityProof,
    ExecutionContext, NativeActivityResult, RuntimeError,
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
    context.require_running_activity(context.connection, activity)?;
    let result = super::published_query::query(
        context.connection,
        context.case_root,
        &input.capture,
        context.cancel,
    )?;
    let payload = serde_json::to_value(&result).map_err(|_| RuntimeError::InvalidOutput)?;
    if serde_json::to_vec(&payload)
        .map_err(|_| RuntimeError::InvalidOutput)?
        .len() as u64
        > context.request.resource_policy.page_bytes
    {
        return Err(RuntimeError::Capacity);
    }
    let proof = SnapshotAnalysisSession::acquire(
        context.case_root,
        &result.capture.source,
        activity
            .subject
            .identity()
            .map_err(|_| RuntimeError::InvalidDefinition)?,
        activity.work.input_capability_versions.clone(),
        StructureAttemptRef {
            attempt_id: context.owner.attempt_id.clone(),
            owner: context.owner.owner_id.clone(),
        },
        activity.work.adapter_id.clone(),
        activity.work.policy_version.clone(),
    )
    .map_err(super::super::proof_state::classify)?
    .seal(&payload)
    .map_err(super::super::proof_state::classify)?;
    context.require_running_activity(context.connection, activity)?;
    let capabilities = vec![result.capability(&activity.scope_id, &proof)?];
    Ok(ActivityOutput {
        proof: Arc::new(ActivityProof::Snapshot(Box::new(proof))),
        capabilities,
        target_results: vec![],
        analysis: None,
        read_plan: None,
        native: Some(NativeActivityResult::PublishedCatalog(result)),
    })
}
