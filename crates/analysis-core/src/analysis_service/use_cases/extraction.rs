use std::time::{Duration, Instant};

use domain::{CaseId, DataSourceId};
use persistence_sqlite::CaseWriteAccess;

use crate::analysis_service::extraction::{
    AnalysisExtractionExecution, ExtractionProgressUpdate, PluginExtractFailure, PluginLoadRecord,
    PreparedExtractionRun,
};
use crate::analysis_service::input::ExtractionAdmission;
use crate::analysis_service::{AnalysisInput, AnalysisRequest, AnalysisServiceError};
use analysis_plugins::plugin_loader::PluginRejection;
use domain::analysis_query::{
    AnalysisExtractionProgressDto, AnalysisWorkProgressDto, AnalysisWorkStageDto,
};

use persistence_sqlite::repositories::AuditAction;
use persistence_sqlite::repositories::AuditRepo;

use super::extraction_progress::analysis_progress_dto;

struct PreparedAttempt {
    budget: ExtractionAdmission,
    parallel: super::parallel_reads::ParallelArtifactReads,
    prepared: PreparedExtractionRun,
    admission_ms: u64,
    read_count: u64,
    read_elapsed: Duration,
}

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
    execute_with_hooks(
        input,
        &request,
        &mut emit,
        prepare_attempt,
        finalize_attempt,
    )
}

fn execute_with_hooks(
    input: &mut AnalysisInput<'_>,
    request: &AnalysisRequest<'_>,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
    mut prepare: impl FnMut(
        &mut AnalysisInput<'_>,
        &AnalysisRequest<'_>,
        &mut dyn FnMut(ExtractionProgressUpdate),
        Option<usize>,
    ) -> Result<PreparedAttempt, AnalysisServiceError>,
    mut finalize: impl FnMut(
        &mut AnalysisInput<'_>,
        &AnalysisRequest<'_>,
        &mut dyn FnMut(ExtractionProgressUpdate),
        PreparedAttempt,
    ) -> Result<AnalysisExtractionExecution, AnalysisServiceError>,
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    let source_gate = crate::analysis_service::extraction::source_extraction_gate(
        input.source_connection(),
        &input.case_id().0,
    )?;
    let _source_owner = source_gate.acquire(&request.cancel, |_| {})?;
    let requested_workers = request.runtime.max_workers();
    let attempt = match prepare(input, request, progress, requested_workers) {
        Ok(attempt) => attempt,
        Err(error)
            if requested_workers != Some(1)
                && matches!(
                    source_kernel::resources::ResourceError::find(&error),
                    Some(source_kernel::resources::ResourceError::Busy)
                ) =>
        {
            super::super::cancellation::ensure_not_cancelled(&request.cancel)?;
            tracing::warn!(
                requested_workers = ?requested_workers,
                "Analysis extraction resource admission was busy; retrying the unpublished attempt with one worker"
            );
            prepare(input, request, progress, Some(1))?
        }
        Err(error) => return Err(error),
    };
    finalize(input, request, progress, attempt)
}

fn prepare_attempt(
    input: &mut AnalysisInput<'_>,
    request: &AnalysisRequest<'_>,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
    max_workers: Option<usize>,
) -> Result<PreparedAttempt, AnalysisServiceError> {
    let admission = Instant::now();
    let budget =
        input.admit_extraction(extraction_buffer_mib(request.categories), &request.cancel)?;
    let admission_ms = u64::try_from(admission.elapsed().as_millis()).unwrap_or(u64::MAX);
    let worker_runtime = request.runtime.clone().with_max_workers(max_workers);
    // Construct readers before entering the extraction floor so long-lived
    // DerivedRbdRuntime and session pools stay bound to publication.resource_pool().
    let parallel = super::parallel_reads::ParallelArtifactReads::new(
        input.case_connection(),
        input.case_root(),
        &worker_runtime,
        input.publication().clone(),
        request.cancel.clone(),
        input.scope().clone(),
    )?
    .with_extraction_pool(budget.pool());
    let platform = input.platform();
    let case_id = input.case_id().0.clone();
    let _extraction_routing = budget.pool().enter();
    let prepared = input.with_source_fence(|source| {
        super::candidate_execution::prepare(
            super::candidate_execution::CandidateExecutionRequest {
                baseline: request.baseline,
                source,
                platform,
                case_id: &case_id,
                categories: request.categories,
                cancel: &request.cancel,
                password: request.browser_password,
                runtime: &worker_runtime,
                parallel: &parallel,
            },
            progress,
        )
    })?;
    Ok(PreparedAttempt {
        budget,
        parallel,
        prepared: prepared.prepared,
        admission_ms,
        read_count: prepared.read_count,
        read_elapsed: prepared.read_elapsed,
    })
}

fn extraction_buffer_mib(categories: &[&str]) -> u64 {
    if categories.len() <= 2 {
        96
    } else {
        192
    }
}

fn finalize_attempt(
    input: &mut AnalysisInput<'_>,
    request: &AnalysisRequest<'_>,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
    attempt: PreparedAttempt,
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    let _extraction_routing = attempt.budget.pool().enter();
    let finalized = input.with_source_fence(|source| {
        Ok(super::candidate_execution::finalize(
            source,
            request.baseline,
            &request.cancel,
            attempt.prepared,
            progress,
        ))
    })?;
    let mut extraction = finalized.result;
    if extraction.is_ok() {
        request.baseline.require_reused_generation(
            &persistence_source::control::generation_name(input.source_connection())?,
        )?;
    }
    super::completion::finish(
        super::completion::CompletionContext {
            input,
            admission_ms: attempt.admission_ms,
            source_read_count: attempt.read_count,
            source_read_elapsed: attempt.read_elapsed,
        },
        &mut extraction,
        &attempt.parallel,
        progress,
        finalized.terminal,
    )?;
    if let Ok(execution) = &mut extraction {
        attempt.parallel.record(execution)?;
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
