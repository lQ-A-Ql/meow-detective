use std::time::{Duration, Instant};

use domain::{CaseId, DataSourceId};
use rusqlite::Connection;

use crate::analysis_service::extraction::{
    AnalysisExtractionExecution, ExtractionProgressUpdate, PluginExtractFailure, PluginLoadRecord,
};
use crate::analysis_service::{AnalysisInput, AnalysisRequest, AnalysisServiceError};
use analysis_plugins::plugin_loader::PluginRejection;
use domain::analysis_query::{
    AnalysisExtractionProgressDto, AnalysisWorkProgressDto, AnalysisWorkStageDto,
};
use evidence_access::file_service::SourceReadContext;
use persistence_sqlite::repositories::audit_repo::{AuditAction, AuditRepo};

use super::extraction_progress::analysis_progress_dto;
pub fn run_bound_analysis(
    input: &AnalysisInput<'_>,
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
    let case_id = input.case_id();
    let source_id = input.source_id();
    let run_id = request.run_id;
    let mut emit = |update: ExtractionProgressUpdate| {
        progress(analysis_progress_dto(case_id, source_id, run_id, update));
    };
    execute(input, request, &mut emit)
}

fn execute(
    input: &AnalysisInput<'_>,
    request: AnalysisRequest<'_>,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    let admission = Instant::now();
    let _budget = input.admit_extraction(&request.cancel)?;
    let admission_ms = u64::try_from(admission.elapsed().as_millis()).unwrap_or(u64::MAX);
    let _source_fence = input.fence_source();
    let _audit_fence = input.fence_case();
    let parallel = (input.platform() == domain::DataSourcePlatform::Linux
        || request.categories.is_empty()
        || request.categories.contains(&"EventLogs"))
    .then(|| {
        super::parallel_reads::ParallelArtifactReads::new(
            input.case_connection(),
            input.case_root(),
            request.runtime,
            input.publication().clone(),
            request.cancel.clone(),
            input.scope().clone(),
        )
    })
    .transpose()?;
    let _parallel_source_fence = parallel
        .as_ref()
        .map(|reads| reads.fence(input.source_connection()));
    let _parallel_case_fence = parallel
        .as_ref()
        .map(|reads| reads.fence(input.case_connection()));
    let mut source_reader = request.runtime.bind(
        SourceReadContext::new_bound(
            input.source_connection(),
            input.case_connection(),
            input.case_root(),
            input.scope().clone(),
        )
        .map_err(|error| AnalysisServiceError::Read(error.to_string()))?,
    );
    if let Some(parallel) = &parallel {
        source_reader = parallel
            .bind(source_reader)
            .map_err(|error| AnalysisServiceError::Read(error.to_string()))?;
    }
    let processing = super::candidate_execution::run(
        super::candidate_execution::CandidateExecutionRequest {
            baseline: request.baseline,
            source: input.source_connection(),
            platform: input.platform(),
            case_id: &input.case_id().0,
            categories: request.categories,
            cancel: &request.cancel,
            password: request.browser_password,
            runtime: request.runtime,
            parallel: parallel.as_ref(),
        },
        &mut source_reader,
        progress,
    );
    let mut extraction = processing.result;
    if extraction.is_ok() {
        request.baseline.require_reused_generation(
            &persistence_source::control::generation::generation_name(input.source_connection())?,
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
        &mut source_reader,
        progress,
        processing.terminal,
    )?;
    if let (Ok(execution), Some(parallel)) = (&mut extraction, parallel) {
        parallel.record(execution)?;
    }
    input.validate()?;
    extraction
}

pub(super) fn finish_extraction<'a>(
    extraction: &mut Result<AnalysisExtractionExecution, AnalysisServiceError>,
    data_source_id: &DataSourceId,
    input: &AnalysisInput<'_>,
    source_reader: &mut SourceReadContext<'a>,
) -> Result<(), AnalysisServiceError> {
    if extraction.is_ok() {
        input.validate()?;
        if let Err(error) = source_reader.flush_derived_filesystem_locators() {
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
    source_reader: &SourceReadContext<'_>,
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
    execution.filesystem_read_metrics = source_reader.filesystem_read_metrics();
    execution.rados_read_metrics = source_reader.rados_read_metrics();
}

/// Write the plugin audit trail of one extraction run into the case audit
/// log (design doc §5: plugin load / refusal / extraction failure). Audit
/// writes are non-fatal: a failing audit insert must never fail the run.
pub(super) fn record_plugin_audit_trail(
    case_conn: &Connection,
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
