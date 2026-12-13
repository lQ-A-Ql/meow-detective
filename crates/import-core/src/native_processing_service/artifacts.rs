use analysis_core::analysis_service::{self, AnalysisInput, AnalysisRequest};

use super::{
    admission::ProcessingInput, result::WorkOutput, NativeProcessingError, NativeProcessingKind,
    NativeProcessingRequest,
};

pub(super) fn execute(
    request: &NativeProcessingRequest<'_>,
    input: &ProcessingInput,
    baseline: &analysis_core::analysis_service::AnalysisBaseline,
) -> Result<WorkOutput, NativeProcessingError> {
    let runtime = request
        .read_runtime
        .clone()
        .with_max_workers(request.max_workers);
    let analysis = AnalysisInput::new(
        request.case_conn,
        &input.source,
        request.case_root,
        input.scope.clone(),
        input.publication.clone(),
        input.platform,
    )?;
    let extraction = AnalysisRequest {
        baseline,
        categories: &[],
        runtime: &runtime,
        cancel: request.cancel.clone(),
        run_id: request.run_id,
        browser_password: None,
    };
    let execution = if matches!(
        request.kind,
        NativeProcessingKind::Email | NativeProcessingKind::Plugins
    ) {
        let categories: &'static [&'static str] = if request.kind == NativeProcessingKind::Plugins {
            &["PluginArtifacts"]
        } else {
            &["Email"]
        };
        crate::source_processing::artifact_execution::execute_selected(
            &analysis,
            extraction,
            categories,
            |update| {
                if let Some(progress) = request.progress {
                    progress.analysis(update);
                }
            },
        )?
    } else {
        crate::source_processing::artifact_execution::execute(&analysis, extraction, |update| {
            if let Some(progress) = request.progress {
                progress.analysis(update);
            }
        })?
    };
    if crate::source_processing::artifact_execution::has_retryable_failures(&execution) {
        return Err(NativeProcessingError::ArtifactReadFailures {
            count: execution.retryable_failure_count,
            diagnostics: execution.dto.warnings,
        });
    }
    let mut output = WorkOutput::new(super::artifact_metrics::output(&execution)?);
    output.generation = Some(execution.output_read_handle());
    output.counts.scanned_inputs = execution.dto.scanned_count;
    output.counts.checkpoint_hits = execution.dto.checkpoint_hit_count;
    output.counts.retryable_failures = execution.retryable_failure_count;
    output.counts.failed_inputs = execution
        .dto
        .diagnostic_counts
        .corrupt_inputs
        .checked_add(execution.dto.diagnostic_counts.read_failures)
        .ok_or(NativeProcessingError::CountOverflow)?;
    output.diagnostics = execution.dto.warnings;
    if input.platform == domain::DataSourcePlatform::Linux
        && request.kind == NativeProcessingKind::Artifacts
        && persistence_source::control::generation::generation_name(&input.source)?
            != baseline.generation_name()
    {
        input.publication.validate()?;
        let _fence = input.publication.fence_connection(&input.source);
        analysis_service::warm_linux_artifact_summary(&input.source, 200)?;
        let facts = analysis_core::linux_evidence_facts::collect_linux_evidence_facts(
            request.case_conn,
            request.case_root,
            &input.case_id,
            &input.source_id,
        );
        super::admission::check_cancel(&request.cancel)?;
        input.publication.validate()?;
        analysis_core::linux_evidence_facts::persist_linux_evidence_facts(
            &input.source,
            &input.source_id,
            &facts,
        )?;
        output.diagnostics.extend(facts.diagnostics);
    }
    Ok(output)
}
