use std::sync::Arc;

use domain::structure::StructureAttemptRef;
use import_core::native_processing_service::{execute_native_processing, NativeProcessingRequest};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisSession;

use super::super::{ActivityDefinition, ActivityOutput, ExecutionContext, RuntimeError};
use super::{binding::ProcessingOperation, control};

pub(super) fn execute(
    operation: &ProcessingOperation,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<ActivityOutput, RuntimeError> {
    control::check_active(context)?;
    let parameters = super::definition::parameters(operation, activity, context)?;
    let writer = persistence_sqlite::open_existing(&context.case_root.join("app.db"))?;
    let owner = context.require_running_activity(&writer, activity)?;
    let session = SnapshotAnalysisSession::acquire(
        context.case_root,
        &parameters.capture.source,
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
    .map_err(super::super::proof_state::classify)?;
    let result = execute_native_processing(NativeProcessingRequest {
        case_conn: &writer,
        case_root: context.case_root,
        case_id: &domain::CaseId(context.request.case_id.clone()),
        source_id: &domain::DataSourceId(parameters.capture.source.source_id.clone()),
        cancel: Arc::clone(context.cancel),
        run_budget: source_kernel::resource_budget::current_pool(),
        kind: operation.kind,
        analysis_mode: parameters.settings.analysis_mode,
        projection_policy: parameters.settings.projection_policy,
        max_workers: parameters.settings.max_workers,
        run_id: &owner.key.run_id,
        progress: operation.progress.as_deref(),
    });
    control::check_active(context)?;
    context.require_running_activity(&writer, activity)?;
    let result = result.map_err(control::processing_error)?;
    if result.source_revision != parameters.capture.source {
        return Err(RuntimeError::InvalidOutput);
    }
    let platform = result.platform;
    let details = serde_json::to_value(result).map_err(|_| RuntimeError::InvalidOutput)?;
    super::super::analysis::validate_output_budget(
        &details,
        context.request.resource_policy.page_bytes,
    )?;
    let proof = session
        .seal(&details)
        .map_err(super::super::proof_state::classify)?;
    control::check_active(context)?;
    let storage = persistence_source::analysis_results::write_analysis_result(
        context.case_root,
        proof.receipt(),
        &details,
    )?;
    proof
        .validate()
        .map_err(super::super::proof_state::classify)?;
    control::check_active(context)?;
    context.require_running_activity(&writer, activity)?;
    super::output::build(
        operation.kind,
        activity,
        parameters,
        platform,
        details,
        proof,
        storage,
    )
}
