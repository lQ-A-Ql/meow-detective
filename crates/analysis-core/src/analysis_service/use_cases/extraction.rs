use std::time::{Duration, Instant};

use domain::{CaseId, DataSourceId};
use persistence_sqlite::CaseWriteAccess;

use crate::analysis_service::extraction::{
    AnalysisExtractionExecution, ExtractionProgressUpdate, PluginExtractFailure, PluginLoadRecord,
};
use crate::analysis_service::{AnalysisInput, AnalysisRequest, AnalysisServiceError};
use analysis_plugins::plugin_loader::PluginRejection;
use domain::analysis_query::{
    AnalysisExtractionProgressDto, AnalysisWorkProgressDto, AnalysisWorkStageDto,
};

use persistence_sqlite::repositories::AuditAction;
use persistence_sqlite::repositories::AuditRepo;

use super::extraction_progress::analysis_progress_dto;
pub fn run_bound_analysis(
    input: &mut AnalysisInput<'_>,
    request: AnalysisRequest<'_>,
    mut progress: impl FnMut(AnalysisExtractionProgressDto),
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    super::super::cancellation::ensure_not_cancelled(&request.cancel)?;
    if request.run_id.trim().is_empty() || request.runtime.max_workers() == Some(0) {
        return Err(AnalysisServiceError::InvalidInput(
            "analysis run identity or worker limit is invalid".into(),
        ));
    }
    if input.platform() == domain::DataSourcePlatform::Android {
        return Err(AnalysisServiceError::Unsupported(
            "Android analysis requires the bound Android analysis operation".into(),
        ));
    }
    crate::analysis_service::validate_analysis_categories(input.platform(), request.categories)?;
    input.validate()?;
    request.baseline.require_input(input)?;
    let case_id = input.case_id().clone();
    let source_id = input.source_id().clone();
    let run_id = request.run_id;
    let mut emit = |update: ExtractionProgressUpdate| {
        progress(analysis_progress_dto(&case_id, &source_id, run_id, update));
    };
    execute(input, request, &mut emit)
}

fn execute(
    input: &mut AnalysisInput<'_>,
    request: AnalysisRequest<'_>,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    let admission = Instant::now();
    let source_gate = crate::analysis_service::extraction::source_extraction_gate(
        input.source_connection(),
        &input.case_id().0,
    )?;
    let _source_owner = source_gate.acquire(&request.cancel, |_| {})?;
    let _budget =
        input.admit_extraction(extraction_buffer_mib(request.categories), &request.cancel)?;
    let admission_ms = u64::try_from(admission.elapsed().as_millis()).unwrap_or(u64::MAX);
    let parallel = super::parallel_reads::ParallelArtifactReads::new(
        input.case_connection(),
        input.case_root(),
        request.runtime,
        input.publication().clone(),
        request.cancel.clone(),
        input.scope().clone(),
    )?;
    execute_with_readers(input, request, progress, &parallel, admission_ms)
}

fn extraction_buffer_mib(categories: &[&str]) -> u64 {
    if categories.len() <= 2 {
        96
    } else {
        192
    }
}

fn execute_with_readers(
    input: &mut AnalysisInput<'_>,
    request: AnalysisRequest<'_>,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
    parallel: &super::parallel_reads::ParallelArtifactReads,
    admission_ms: u64,
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    let platform = input.platform();
    let case_id = input.case_id().0.clone();
    let processing = input.with_source_fence(|source| {
        Ok(super::candidate_execution::run(
            super::candidate_execution::CandidateExecutionRequest {
                baseline: request.baseline,
                source,
                platform,
                case_id: &case_id,
                categories: request.categories,
                cancel: &request.cancel,
                password: request.browser_password,
                runtime: request.runtime,
                parallel,
            },
            progress,
        ))
    })?;
    let mut extraction = processing.result;
    if extraction.is_ok() {
        request.baseline.require_reused_generation(
            &persistence_source::control::generation_name(input.source_connection())?,
        )?;
    }
    super::completion::finish(
        super::completion::CompletionContext {
            input,
            admission_ms,
            source_read_count: processing.read_count,
            source_read_elapsed: processing.read_elapsed,
        },
        &mut extraction,
        parallel,
        progress,
        processing.terminal,
    )?;
    if let Ok(execution) = &mut extraction {
        parallel.record(execution)?;
    }
    input.validate()?;
    extraction
}

pub(super) fn finish_extraction(
    extraction: &mut Result<AnalysisExtractionExecution, AnalysisServiceError>,
    data_source_id: &DataSourceId,
    input: &mut AnalysisInput<'_>,
    readers: &super::parallel_reads::ParallelArtifactReads,
) -> Result<(), AnalysisServiceError> {
    if extraction.is_ok() {
        input.validate()?;
        if let Err(error) = input.with_source_fence(|source| {
            readers
                .flush_derived_filesystem_locators(source)
                .map_err(|error| AnalysisServiceError::Read(error.to_string()))
        }) {
            tracing::warn!(data_source_id = %data_source_id.0, error = %error, "Derived filesystem locator acceleration hints could not be persisted");
        }
    }
    Ok(())
}

pub(super) fn record_extraction_metrics(
    execution: &mut AnalysisExtractionExecution,
    admission_ms: u64,
    source_read_count: u64,
    source_read_elapsed: Duration,
) {
    execution.work_metrics.insert(
        0,
        AnalysisWorkProgressDto {
            stage: AnalysisWorkStageDto::Admission,
            elapsed_ms: admission_ms,
            records: 0,
            bytes: 0,
            complete: true,
        },
    );
    execution.source_read_count = source_read_count;
    execution.source_read_elapsed_ms =
        u64::try_from(source_read_elapsed.as_millis()).unwrap_or(u64::MAX);
}

/// Write the plugin audit trail of one extraction run into the case audit
/// log (design doc §5: plugin load / refusal / extraction failure). Audit
/// writes are non-fatal: a failing audit insert must never fail the run.
pub(super) fn record_plugin_audit_trail(
    case_conn: &(impl CaseWriteAccess + ?Sized),
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    plugin_loads: &[PluginLoadRecord],
    plugin_rejections: &[PluginRejection],
    plugin_extract_failures: &[PluginExtractFailure],
) {
    if plugin_loads.is_empty() && plugin_rejections.is_empty() && plugin_extract_failures.is_empty()
    {
        return;
    }
    let repo = AuditRepo::new(case_conn);
    for load in plugin_loads {
        let details = serde_json::json!({
            "pluginId": load.plugin_id(),
            "pluginVersion": load.plugin_version(),
            "dataSourceId": data_source_id.0,
        })
        .to_string();
        log_audit_outcome(repo.log(
            Some(&case_id.0),
            "system",
            &AuditAction::PluginLoad,
            Some(load.plugin_id()),
            &details,
        ));
    }
    for rejection in plugin_rejections {
        let details = serde_json::json!({
            "path": rejection.path.display().to_string(),
            "reason": rejection.reason,
            "dataSourceId": data_source_id.0,
        })
        .to_string();
        log_audit_outcome(repo.log(
            Some(&case_id.0),
            "system",
            &AuditAction::PluginReject,
            None,
            &details,
        ));
    }
    for failure in plugin_extract_failures {
        let details = serde_json::json!({
            "pluginId": failure.plugin_id,
            "path": failure.source_path,
            "error": failure.error,
            "dataSourceId": data_source_id.0,
        })
        .to_string();
        log_audit_outcome(repo.log(
            Some(&case_id.0),
            "system",
            &AuditAction::PluginExtractFailed,
            Some(&failure.plugin_id),
            &details,
        ));
    }
}

fn log_audit_outcome(result: persistence_sqlite::DbResult<()>) {
    if let Err(error) = result {
        tracing::warn!("plugin audit event could not be recorded: {error}");
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/use_cases/extraction.rs"]
mod tests;
