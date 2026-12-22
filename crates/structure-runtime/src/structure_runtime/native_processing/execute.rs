use std::sync::Arc;

use crate::runs::execute_native_processing;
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
        persistence_sqlite::CaseWriteSession::open_existing(&context.case_root.join("app.db"))
            .inspect_err(|error| report_failure("case-write-session", error))?;
    let owner = context.require_running_activity(&writer, activity)?;
    let scope = source_kernel::source_runtime::acquire_published_scope(
        context.case_root,
        &parameters.capture.source,
    )
    .inspect_err(|error| report_failure("published-scope", error))
    .map_err(super::super::proof_state::classify)?;
    let session = context
        .snapshot_session(activity, scope.clone())
        .inspect_err(|error| report_failure("snapshot-session", error))?;
    let result = execute_native_processing(NativeProcessingRequest {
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
    });
    context.check_active()?;
    context.require_running_activity(&writer, activity)?;
    let result = result
        .inspect_err(|error| report_failure("native-processing", error))
        .map_err(control::processing_error)?;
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
        .inspect_err(|error| report_failure("seal", error))
        .map_err(super::super::proof_state::classify)?;
    context.check_active()?;
    let storage = persistence_source::analysis_results::write_analysis_result(
        context.case_root,
        proof.receipt(),
        &details,
    )
    .inspect_err(|error| report_failure("result-storage", error))?;
    proof
        .validate()
        .inspect_err(|error| report_failure("proof-validation", error))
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

// Report the first failing stage before the runtime maps the error to a goal failure.
// Do not format errors directly: their messages may contain evidence paths.
fn report_failure(stage: &'static str, error: &(dyn std::error::Error + 'static)) {
    use crate::runs::NativeProcessingError;
    use domain::error::ServiceErrorCategory;

    if std::env::var_os("MEOW_CI_NATIVE_FAILURE_DIAGNOSTICS").as_deref()
        != Some(std::ffi::OsStr::new("1"))
    {
        return;
    }

    let mut cause = Some(error);
    let mut category = None;
    let mut artifact_read_failures = None;
    let mut io_kind = None;
    let mut os_code = None;
    let mut detail = None;
    for _ in 0..16 {
        let Some(error) = cause else { break };
        if let Some(error) = error.downcast_ref::<NativeProcessingError>() {
            use analysis_core::analysis_service::AnalysisServiceError;
            category = Some(error.category());
            detail = Some(match error {
                NativeProcessingError::Analysis(AnalysisServiceError::Read(message)) => {
                    if message.contains("Evidence resources are busy") {
                        "analysis-read-resource-busy"
                    } else if message.contains("input length changed or was truncated") {
                        "analysis-read-input-length"
                    } else {
                        "analysis-read"
                    }
                }
                NativeProcessingError::Analysis(AnalysisServiceError::Scope(_)) => "analysis-scope",
                NativeProcessingError::Analysis(AnalysisServiceError::Db(_)) => "analysis-database",
                NativeProcessingError::Analysis(_) => "analysis",
                NativeProcessingError::Storage(_) => "storage",
                NativeProcessingError::Evidence(_) => "evidence",
                NativeProcessingError::Database(_) => "database",
                NativeProcessingError::ArtifactReadFailures { .. } => "artifact-read-failures",
                _ => "other",
            });
            if let NativeProcessingError::ArtifactReadFailures { count, .. } = error {
                artifact_read_failures = Some(*count);
            }
            // Transparent wrappers may skip the wrapped value in source().
            if let NativeProcessingError::Io(error) = error {
                io_kind = Some(error.kind());
                os_code = error.raw_os_error();
            }
        }
        if let Some(error) = error.downcast_ref::<std::io::Error>() {
            io_kind = Some(error.kind());
            os_code = error.raw_os_error().or(os_code);
        }
        cause = error.source();
    }
    // Let Nextest capture the child process's stderr without needing a tracing subscriber.
    use std::io::Write;
    let _ = writeln!(
        std::io::stderr().lock(),
        "meow-native-failure stage={stage} category={category:?} io_kind={io_kind:?} os_code={os_code:?} artifact_read_failures={artifact_read_failures:?} detail={detail:?}"
    );
}
