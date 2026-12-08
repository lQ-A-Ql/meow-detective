use std::path::Path;
use std::sync::{atomic::AtomicBool, Arc};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

use domain::{CaseId, DataSourceId};
use rusqlite::Connection;

use super::source::open_ready_analysis_source;
use crate::analysis_service::extraction::{
    AnalysisExtractionExecution, ExtractionProgressUpdate, PluginExtractFailure, PluginLoadRecord,
};
use crate::analysis_service::AnalysisServiceError;
use analysis_plugins::plugin_loader::PluginRejection;
use domain::analysis_query::{
    AnalysisExtractionProgressDto, AnalysisExtractionRunDto, AnalysisWorkProgressDto,
    AnalysisWorkStageDto,
};
use evidence_access::file_service::SourceReadContext;
use persistence_sqlite::repositories::audit_repo::{AuditAction, AuditRepo};

use super::extraction_progress::analysis_progress_dto;
use super::runtime::AnalysisSourceReadRuntime;

pub struct AnalysisExtractionProgressContext<'a> {
    pub source_runtime: &'a AnalysisSourceReadRuntime,
    pub run_id: &'a str,
    pub browser_password: Option<Zeroizing<String>>,
}

impl<'a> AnalysisExtractionProgressContext<'a> {
    #[must_use]
    pub fn new(source_runtime: &'a AnalysisSourceReadRuntime, run_id: &'a str) -> Self {
        Self {
            source_runtime,
            run_id,
            browser_password: None,
        }
    }

    pub fn with_browser_password(mut self, password: String) -> Self {
        self.browser_password = Some(Zeroizing::new(password));
        self
    }
}

struct AnalysisExecutionControl<'a> {
    scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    cancel_token: Arc<AtomicBool>,
    source_runtime: &'a AnalysisSourceReadRuntime,
    progress: &'a mut dyn FnMut(ExtractionProgressUpdate),
    browser_password: Option<&'a str>,
}

pub fn run_source_analysis_extraction(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    categories: &[&str],
) -> Result<AnalysisExtractionRunDto, AnalysisServiceError> {
    let cancel_token = Arc::new(AtomicBool::new(false));
    run_source_analysis_extraction_with_cancel(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        categories,
        cancel_token,
    )
}

pub fn run_source_analysis_extraction_with_cancel(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    categories: &[&str],
    cancel_token: Arc<AtomicBool>,
) -> Result<AnalysisExtractionRunDto, AnalysisServiceError> {
    run_source_analysis_extraction_execution_with_cancel(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        categories,
        cancel_token,
    )
    .map(|execution| execution.dto)
}

pub fn run_source_analysis_extraction_with_progress(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    categories: &[&str],
    context: AnalysisExtractionProgressContext<'_>,
    progress: impl FnMut(AnalysisExtractionProgressDto),
) -> Result<AnalysisExtractionRunDto, AnalysisServiceError> {
    run_source_analysis_extraction_with_progress_and_cancel(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        categories,
        context,
        Arc::new(AtomicBool::new(false)),
        progress,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn run_source_analysis_extraction_with_progress_and_cancel(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    categories: &[&str],
    context: AnalysisExtractionProgressContext<'_>,
    cancel_token: Arc<AtomicBool>,
    progress: impl FnMut(AnalysisExtractionProgressDto),
) -> Result<AnalysisExtractionRunDto, AnalysisServiceError> {
    run_source_analysis_extraction_execution_with_progress_and_cancel(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        categories,
        context,
        cancel_token,
        progress,
    )
    .map(|execution| execution.dto)
}

#[allow(clippy::too_many_arguments)]
pub fn run_source_analysis_extraction_execution_with_progress_and_cancel(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    categories: &[&str],
    context: AnalysisExtractionProgressContext<'_>,
    cancel_token: Arc<AtomicBool>,
    mut progress: impl FnMut(AnalysisExtractionProgressDto),
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    super::super::cancellation::ensure_not_cancelled(&cancel_token)?;
    let mut emit = |update: ExtractionProgressUpdate| {
        progress(analysis_progress_dto(
            case_id,
            data_source_id,
            context.run_id,
            update,
        ));
    };
    let control = AnalysisExecutionControl {
        scope: super::source::catalog_scope(case_conn, case_root, case_id, data_source_id)?,
        cancel_token,
        source_runtime: context.source_runtime,
        progress: &mut emit,
        browser_password: context.browser_password.as_deref().map(String::as_str),
    };
    run_source_analysis_extraction_execution_with_progress(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        categories,
        control,
    )
}

pub fn run_source_analysis_extraction_execution_with_cancel(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    categories: &[&str],
    cancel_token: Arc<AtomicBool>,
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    super::super::cancellation::ensure_not_cancelled(&cancel_token)?;
    let runtime = AnalysisSourceReadRuntime::default();
    let mut ignore_progress = |_update: ExtractionProgressUpdate| {};
    let control = AnalysisExecutionControl {
        scope: super::source::catalog_scope(case_conn, case_root, case_id, data_source_id)?,
        cancel_token,
        source_runtime: &runtime,
        progress: &mut ignore_progress,
        browser_password: None,
    };
    run_source_analysis_extraction_execution_with_progress(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        categories,
        control,
    )
}

fn run_source_analysis_extraction_execution_with_progress(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    categories: &[&str],
    control: AnalysisExecutionControl<'_>,
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    control.scope.validate_cached()?;
    control.source_runtime.validate_publication()?;
    let admission = Instant::now();
    let _budget = control
        .source_runtime
        .admit_extraction(&control.cancel_token)?;
    let admission_ms = u64::try_from(admission.elapsed().as_millis()).unwrap_or(u64::MAX);
    let source = open_ready_analysis_source(case_conn, case_root, case_id, data_source_id)?;
    let _source_fence = control.source_runtime.fence(&source.connection);
    let _audit_fence = control.source_runtime.fence(case_conn);
    if source.platform == domain::DataSourcePlatform::Android {
        return Err(AnalysisServiceError::Unsupported(
            "use the Android analysis command for Android sources".to_string(),
        ));
    }
    let parallel = (source.platform == domain::DataSourcePlatform::Linux
        || categories.is_empty()
        || categories.contains(&"EventLogs"))
    .then(|| {
        super::parallel_reads::ParallelArtifactReads::new(
            case_conn,
            case_root,
            control.source_runtime,
            control.cancel_token.clone(),
            control.scope.clone(),
        )
    })
    .transpose()?;
    let _parallel_source_fence = parallel
        .as_ref()
        .map(|reads| reads.fence(&source.connection));
    let _parallel_case_fence = parallel.as_ref().map(|reads| reads.fence(case_conn));
    let mut source_reader = control.source_runtime.bind(
        SourceReadContext::new_bound(
            &source.connection,
            case_conn,
            case_root,
            control.scope.clone(),
        )
        .map_err(|error| AnalysisServiceError::Read(error.to_string()))?,
    );
    if let Some(parallel) = &parallel {
        source_reader = parallel
            .bind(source_reader)
            .map_err(|error| AnalysisServiceError::Read(error.to_string()))?;
    }
    let progress = control.progress;
    let processing = super::candidate_execution::run(
        super::candidate_execution::CandidateExecutionRequest {
            source: &source,
            case_id: &case_id.0,
            categories,
            cancel: &control.cancel_token,
            password: control.browser_password,
            max_workers: control.source_runtime.max_workers(),
            parallel: parallel.as_ref(),
        },
        &mut source_reader,
        progress,
    );
    let mut extraction = processing.result;
    super::completion::finish(
        super::completion::CompletionContext {
            case_conn,
            case_root,
            case_id,
            source_id: data_source_id,
            runtime: control.source_runtime,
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
    extraction
}

pub(super) fn finish_extraction<'a>(
    extraction: &mut Result<AnalysisExtractionExecution, AnalysisServiceError>,
    data_source_id: &DataSourceId,
    source_runtime: &AnalysisSourceReadRuntime,
    source_reader: &mut SourceReadContext<'a>,
) -> Result<(), AnalysisServiceError> {
    if extraction.is_ok() {
        source_runtime.validate_publication()?;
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

pub struct ImportSourceExtractionRequest<'a> {
    pub scope: &'a source_kernel::source_runtime::read_scope::SourceReadScope,
    pub case_conn: &'a Connection,
    pub case_root: &'a Path,
    pub case_id: &'a CaseId,
    pub source: &'a DataSourceId,
    pub categories: &'a [&'a str],
    pub runtime: &'a AnalysisSourceReadRuntime,
    pub cancel_token: Arc<AtomicBool>,
    pub run_id: &'a str,
}

pub fn run_import_source_extraction(
    request: ImportSourceExtractionRequest<'_>,
    mut progress: impl FnMut(AnalysisExtractionProgressDto),
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    let mut emit = |update: ExtractionProgressUpdate| {
        progress(analysis_progress_dto(
            request.case_id,
            request.source,
            request.run_id,
            update,
        ));
    };
    run_source_analysis_extraction_execution_with_progress(
        request.case_conn,
        request.case_root,
        request.case_id,
        request.source,
        request.categories,
        AnalysisExecutionControl {
            scope: request.scope.clone(),
            cancel_token: request.cancel_token,
            source_runtime: request.runtime,
            progress: &mut emit,
            browser_password: None,
        },
    )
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
            "pluginId": load.plugin_id,
            "pluginVersion": load.plugin_version,
            "dataSourceId": data_source_id.0,
        })
        .to_string();
        log_audit_outcome(repo.log(
            Some(&case_id.0),
            "system",
            &AuditAction::PluginLoad,
            Some(&load.plugin_id),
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
