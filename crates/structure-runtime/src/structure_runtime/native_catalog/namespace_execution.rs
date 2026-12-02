use std::sync::Arc;

use domain::structure::{SourceCaptureRef, StructureAttemptRef, TargetCoverage, TargetSelector};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisSession;

use super::{
    super::{
        ActivityDefinition, ActivityOutput, ActivityProof, ExecutionContext, NamespaceRun,
        NamespaceRunMode, NamespaceRunRequest, NativeActivityResult, RuntimeError,
    },
    namespace_definition::{query, NamespaceParameters},
    namespace_result::NativeNamespaceResult,
};

pub(super) fn execute(
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<ActivityOutput, RuntimeError> {
    let parameters: NamespaceParameters = serde_json::from_value(activity.parameters.clone())
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let target = activity
        .subject
        .target()
        .ok_or(RuntimeError::InvalidDefinition)?;
    let Some(TargetCoverage::Namespace(coverage)) = &activity.requested_coverage else {
        return Err(RuntimeError::InvalidDefinition);
    };
    validate_input(&parameters, activity, context)?;
    let writer = persistence_sqlite::open_existing(&context.case_root.join("app.db"))?;
    context.require_running_activity(&writer, activity)?;
    let mut run = open(&writer, &parameters, activity, context)?;
    let TargetCoverage::Namespace(input_coverage) = &parameters.input.coverage else {
        return Err(RuntimeError::InvalidDefinition);
    };
    if run.report().checkpoint.snapshot_id != input_coverage.context.version.native_value
        || run.report().checkpoint.query_sha256 != coverage.query_sha256
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    advance(&mut run, &writer, activity, context)?;
    let mut result = NativeNamespaceResult {
        capture: parameters.capture,
        target: target.clone(),
        coverage: coverage.clone(),
        checkpoint: run.report().checkpoint,
        verify_content: activity
            .required_capabilities
            .contains(&domain::structure::CapabilityKind::FileRange),
        page_bytes: context.request.resource_policy.page_bytes,
        page_rows: context.request.resource_policy.page_rows,
        records_order: super::namespace_pages::NAMESPACE_RECORD_ORDER.into(),
        records_sha256: String::new(),
        pages_sha256: String::new(),
    };
    super::namespace_storage::seal(
        &mut result,
        context.case_root,
        context.cancel,
        context.request.resource_policy.deadline_unix_ms,
    )?;
    context.require_running_activity(&writer, activity)?;
    super::namespace_result::require_checkpoint(&result, &writer)?;
    let payload = serde_json::to_value(&result).map_err(|_| RuntimeError::InvalidOutput)?;
    let required = serde_json::to_vec(&payload)
        .map_err(|_| RuntimeError::InvalidOutput)?
        .len() as u64;
    if required > context.request.resource_policy.page_bytes {
        return Err(RuntimeError::Target(
            domain::structure::TargetFailure::ResourceLimit {
                resource: domain::structure::ResourceKind::Bytes,
                required,
                limit: context.request.resource_policy.page_bytes,
            },
        ));
    }
    let proof = SnapshotAnalysisSession::acquire(
        context.case_root,
        &result.capture.source,
        activity
            .subject
            .identity()
            .map_err(|_| RuntimeError::InvalidOutput)?,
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
    let capabilities = vec![result.capability(activity, &proof)?];
    let target_results = vec![result.target_result(activity, &proof)?];
    Ok(ActivityOutput {
        proof: Arc::new(ActivityProof::Snapshot(Box::new(proof))),
        capabilities,
        target_results,
        analysis: None,
        read_plan: None,
        native: Some(NativeActivityResult::Namespace(result)),
    })
}

fn open(
    writer: &rusqlite::Connection,
    parameters: &NamespaceParameters,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<NamespaceRun, RuntimeError> {
    let target = activity
        .subject
        .target()
        .ok_or(RuntimeError::InvalidDefinition)?;
    let (query, root_id) = query(
        &parameters.capture,
        target,
        context.request.resource_policy.page_rows,
    )?;
    let mode = if activity
        .required_capabilities
        .contains(&domain::structure::CapabilityKind::FileRange)
    {
        NamespaceRunMode::VerifyContent {
            ranges: match target {
                TargetSelector::File { range, .. } => range.map(|range| vec![range]),
                _ => None,
            },
        }
    } else {
        NamespaceRunMode::Inventory
    };
    NamespaceRun::open(
        writer,
        context.case_root,
        NamespaceRunRequest {
            source: parameters.capture.source.clone(),
            query,
            root_id,
            mode,
            policy: context.request.resource_policy.clone(),
            run_id: context
                .require_running_activity(writer, activity)?
                .activity_run_id()
                .map_err(|_| RuntimeError::LostOwner)?,
            attempt: StructureAttemptRef {
                attempt_id: context.owner.attempt_id.clone(),
                owner: context.owner.owner_id.clone(),
            },
        },
    )
    .map_err(super::namespace::namespace_error)
}

fn advance(
    run: &mut NamespaceRun,
    writer: &rusqlite::Connection,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<(), RuntimeError> {
    while !run.report().checkpoint.eof {
        source_kernel::source_runtime::range_view::check_active(
            context.cancel,
            context.request.resource_policy.deadline_unix_ms,
        )
        .map_err(super::super::proof_state::classify)?;
        context.require_running_activity(writer, activity)?;
        run.advance(writer, context.case_root, context.cancel)
            .map_err(super::namespace::namespace_error)?;
    }
    Ok(())
}

fn validate_input(
    parameters: &NamespaceParameters,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<(), RuntimeError> {
    if !activity
        .work
        .input_capability_versions
        .contains(&parameters.input.id)
        || parameters.input.revision != parameters.capture.source.revision
        || parameters.capture.source.case_id != context.request.case_id
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    let proof = context
        .input_proofs
        .get(&parameters.input.id)
        .ok_or(RuntimeError::InvalidDefinition)?;
    proof
        .validate()
        .map_err(super::super::proof_state::classify)?;
    if proof.source_revision() != &parameters.capture.source {
        return Err(RuntimeError::InvalidDefinition);
    }
    let capture: &SourceCaptureRef = &parameters.capture;
    capture
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    Ok(())
}
