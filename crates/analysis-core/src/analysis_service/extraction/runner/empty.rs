//! Completion path for analysis runs that discovered nothing to extract.
use super::super::progress::ExtractionProgressReporter;
use super::super::state::ExtractionState;
use super::super::PluginLoadRecord;
use super::AnalysisExtractionExecution;
use crate::analysis_service::capability::AnalysisCapability;
use crate::analysis_service::error::AnalysisServiceError;
use analysis_plugins::plugin_loader::PluginRejection;
use chrono::Utc;
use persistence_source::SourceWriteSession;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

/// Complete a run without candidates or pending outputs.
pub(super) fn complete_empty_run(
    request: EmptyRun<'_>,
    progress_reporter: &mut ExtractionProgressReporter<'_>,
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    let EmptyRun {
        conn,
        selected,
        discovery_started,
        plugin_loads,
        plugin_rejections,
        cancel_token,
        baseline,
    } = request;
    progress_reporter.emit_preparing();
    progress_reporter.begin_extraction();
    progress_reporter.begin_persisting();
    crate::analysis_service::cancellation::ensure_not_cancelled(cancel_token)?;
    let persistence_started = Instant::now();
    let mut state = ExtractionState::new(selected);
    let mut committed = None;
    if let Some(baseline) = baseline {
        if !baseline.permits_checkpoints(conn)? {
            let source = super::super::output_persistence::resolve_output_data_source_id(conn)?;
            let output = super::super::native_output::baseline::begin_streaming_from_baseline(
                conn,
                &source,
                baseline,
                cancel_token,
                |_| {},
            )?;
            let staged = output.seal(cancel_token, |_, _| {})?;
            committed = Some(super::super::output_persistence::commit_analysis_control(
                conn, &mut state, staged,
            )?);
        }
    }
    let output = match committed {
        Some(output) => output.database().read_handle(),
        None => persistence_source::runtime::require_source_store(conn)?,
    };
    let count = super::super::output_persistence::output_artifact_count(conn, &output)?;
    let dto = state.into_dto(count, Utc::now().to_rfc3339());
    progress_reporter.report_work(
        super::AnalysisWorkStageDto::ResultBuilding,
        persistence_started,
        dto.artifact_count,
        0,
        true,
    );
    progress_reporter.complete();
    Ok(AnalysisExtractionExecution {
        output,
        dto,
        retryable_failure_count: 0,
        discovery_elapsed_ms: super::elapsed_millis(discovery_started),
        processing_elapsed_ms: 0,
        persistence_elapsed_ms: super::elapsed_millis(persistence_started),
        work_metrics: progress_reporter.take_work_metrics(),
        source_read_count: 0,
        source_read_elapsed_ms: 0,
        filesystem_read_metrics: evidence_core::FileSystemReadMetrics::default(),
        rados_read_metrics:
            ceph_reconstruction::ceph_reconstruction::RadosProviderReadMetrics::default(),
        plugin_loads,
        plugin_rejections,
        plugin_extract_failures: Vec::new(),
    })
}

pub(super) struct EmptyRun<'run> {
    pub conn: &'run mut SourceWriteSession,
    pub selected: &'run [AnalysisCapability],
    pub discovery_started: Instant,
    pub plugin_loads: Vec<PluginLoadRecord>,
    pub plugin_rejections: Vec<PluginRejection>,
    pub cancel_token: &'run AtomicBool,
    pub baseline: Option<&'run super::super::AnalysisBaseline>,
}
