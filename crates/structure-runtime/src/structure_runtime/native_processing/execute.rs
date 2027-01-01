use std::sync::Arc;

use crate::native_processing_service::execute_in_run;
use crate::runs::NativeProcessingRequest;

use super::super::{ActivityDefinition, ActivityOutput, ExecutionContext, RuntimeError};
use super::{binding::ProcessingOperation, control};

pub(super) fn execute(
    operation: &ProcessingOperation,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<ActivityOutput, RuntimeError> {
    context.check_active()?;
    let parameters = super::definition::parameters(operation, activity, context)?;
    let mut writer =
        persistence_sqlite::CaseWriteSession::open_existing(&context.case_root.join("app.db"))?;
    let owner = context.require_running_activity(&writer, activity)?;
    let scope = source_kernel::source_runtime::acquire_published_scope(
        context.case_root,
        &parameters.capture.source,
    )
    .map_err(super::super::proof_state::classify)?;
    let session = context.snapshot_session(activity, scope.clone())?;
    let request = NativeProcessingRequest {
        case_conn: &mut writer,
        case_root: context.case_root,
        capture: parameters.capture.clone(),
        scope,
        cancel: Arc::clone(context.cancel),
        run_budget: source_kernel::resources::current_pool(),
        kind: operation.kind,
        analysis_mode: parameters.settings.analysis_mode,
        projection_policy: parameters.settings.projection_policy,
        max_workers: parameters.settings.max_workers,
        read_runtime: operation.read_runtime.clone(),
        run_id: &owner.key.run_id,
        progress: operation.progress.as_deref(),
    };
    let result = execute_in_run(request, &context.resources.timeline_digests);
    context.check_active()?;
    context.require_running_activity(&writer, activity)?;
    let result = result.map_err(control::processing_error)?;
    if result.source_revision != parameters.capture.source
        || result.manifest.plugin_policy != parameters.plugin_policy
    {
        return Err(RuntimeError::InvalidOutput);
    }
    let platform = result.platform;
    let details = serde_json::to_value(result)?;
    super::super::analysis::validate_output_budget(
        &details,
        context.request.resource_policy.page_bytes,
    )?;
    let proof = session
        .seal(&details)
        .map_err(super::super::proof_state::classify)?;
    context.check_active()?;
    let storage = persistence_source::analysis_results::write_analysis_result(
        context.case_root,
        proof.receipt(),
        &details,
    )?;
    proof
        .validate()
        .map_err(super::super::proof_state::classify)?;
    context.check_active()?;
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
