use domain::import::{ImportPhase, ImportPhaseMetrics, ImportPhaseProgress, ImportPhaseState};

use super::parsing::{
    profile_f64, profile_nonzero_u64, profile_u64, profile_value, rows_from_profile,
};
use super::results::{cache_statuses_from_profile, partial_results_from_profile};
use crate::import_pipeline::emit::ImportEventSink;

pub(crate) fn emit_phase_profile(
    event_sink: Option<&dyn ImportEventSink>,
    job_id: &domain::JobId,
    case_id: &domain::CaseId,
    data_source_id: Option<&domain::DataSourceId>,
    progress: u32,
    detail: String,
    cancel_requested: bool,
) {
    emit_import_profile_progress(
        event_sink,
        job_id,
        case_id,
        data_source_id,
        progress,
        &detail,
        cancel_requested,
    );
}

pub(crate) fn emit_import_profile_progress(
    event_sink: Option<&dyn ImportEventSink>,
    job_id: &domain::JobId,
    case_id: &domain::CaseId,
    data_source_id: Option<&domain::DataSourceId>,
    progress: u32,
    detail: &str,
    cancel_requested: bool,
) {
    tracing::info!("Import profile for {}: {}", job_id.0, detail);
    let phase_progress = import_phase_progress_from_profile(
        job_id,
        case_id,
        data_source_id,
        progress,
        detail,
        cancel_requested,
    );
    emit_progress(event_sink, &phase_progress);
}

pub(crate) fn emit_timed_phase_profile(
    ctx: &crate::import_pipeline::context::ImportJobContext<'_>,
    phase: ImportPhase,
    state: ImportPhaseState,
    percent: u32,
    elapsed: std::time::Duration,
    detail: String,
) -> Result<(), transport::CommandError> {
    let mut progress = import_phase_progress_from_profile(
        ctx.job_id,
        ctx.case_id,
        ctx.ds.map(|source| &source.id),
        percent,
        &detail,
        ctx.cancel_requested(),
    );
    progress.phase = phase;
    progress.state = state;
    progress.metrics.elapsed_ms = Some(elapsed.as_millis().min(u64::MAX as u128) as u64);
    if let Some(profiler) = &ctx.profiler {
        profiler
            .record_progress(&progress)
            .map_err(transport::CommandError::from_typed_service_error)?;
    }
    emit_progress(ctx.event_sink(), &progress);
    Ok(())
}

fn emit_progress(event_sink: Option<&dyn ImportEventSink>, phase_progress: &ImportPhaseProgress) {
    crate::import_pipeline::emit::emit_import_phase_progress(event_sink, phase_progress);
    for result in &phase_progress.partial_results {
        crate::import_pipeline::emit::emit_import_partial_result(event_sink, result);
    }
    let source = phase_progress
        .data_source_id
        .clone()
        .map(domain::DataSourceId);
    for status in cache_statuses_from_profile(source.as_ref(), &phase_progress.detail) {
        crate::import_pipeline::emit::emit_cache_index_status(event_sink, &status);
    }
    crate::import_pipeline::emit::emit_job_progress(
        event_sink,
        &phase_progress.job_id,
        phase_progress.percent,
        &phase_progress.detail,
    );
}

pub fn import_phase_progress_from_profile(
    job_id: &domain::JobId,
    case_id: &domain::CaseId,
    data_source_id: Option<&domain::DataSourceId>,
    progress: u32,
    detail: &str,
    cancel_requested: bool,
) -> ImportPhaseProgress {
    ImportPhaseProgress {
        job_id: job_id.0.clone(),
        case_id: case_id.0.clone(),
        data_source_id: data_source_id.map(|id| id.0.clone()),
        phase: import_phase_from_profile(detail, progress),
        state: import_phase_state_from_profile(detail, cancel_requested),
        percent: progress.min(99),
        detail: detail.to_string(),
        metrics: import_phase_metrics_from_profile(detail),
        partial_results: partial_results_from_profile(data_source_id, detail),
        cancellable: progress < 99,
        cancel_requested,
    }
}

fn import_phase_from_profile(detail: &str, progress: u32) -> ImportPhase {
    match profile_value(detail, "phase").as_deref() {
        Some("attach") => ImportPhase::Attach,
        Some("probe") | Some("probe-resume") | Some("reader-build") => ImportPhase::Probe,
        Some("enumeration") => ImportPhase::Enumerate,
        Some("enum-merge") => ImportPhase::MergeEnumeration,
        Some("analysis-start") | Some("analysis") => ImportPhase::Analyze,
        Some("analysis-admission") => ImportPhase::Analyze,
        Some("analysis-merge") | Some("analysis-summary") => ImportPhase::MergeAnalysis,
        Some("search-index") => ImportPhase::MergeAnalysis,
        Some("source-index") => ImportPhase::BuildIndexes,
        Some("timeline") => ImportPhase::Timeline,
        Some("checkpoint") => ImportPhase::Checkpoint,
        Some("post-import") => ImportPhase::MergeAnalysis,
        Some("post-ready") => ImportPhase::PostReady,
        Some("finalize") | Some("post-import-skip") | Some("total") => ImportPhase::Finalize,
        _ if progress < 25 => ImportPhase::Attach,
        _ if progress < 70 => ImportPhase::Enumerate,
        _ if progress < 84 => ImportPhase::Analyze,
        _ if progress < 95 => ImportPhase::MergeAnalysis,
        _ => ImportPhase::Finalize,
    }
}

fn import_phase_state_from_profile(detail: &str, cancel_requested: bool) -> ImportPhaseState {
    if cancel_requested {
        return ImportPhaseState::Cancelling;
    }
    let lower = detail.to_ascii_lowercase();
    if lower.contains("cancel") {
        ImportPhaseState::Cancelling
    } else if lower.contains("skipped")
        || profile_value(detail, "phase").as_deref() == Some("post-import-skip")
    {
        ImportPhaseState::Skipped
    } else if lower.contains("complete")
        || lower.contains("ready")
        || lower.contains("already merged")
    {
        ImportPhaseState::Completed
    } else if lower.contains("failed") || lower.contains("hard limit exceeded") {
        ImportPhaseState::Failed
    } else {
        ImportPhaseState::Running
    }
}

fn import_phase_metrics_from_profile(detail: &str) -> ImportPhaseMetrics {
    let (rows_processed, rows_total) = rows_from_profile(detail);
    let bytes_processed = profile_u64(detail, "bytes")
        .or_else(|| profile_u64(detail, "dataMb").map(|mb| mb.saturating_mul(1024 * 1024)))
        .unwrap_or(0);
    ImportPhaseMetrics {
        elapsed_ms: profile_u64(detail, "elapsedMs"),
        rss_mb: profile_u64(detail, "rssMb").unwrap_or(0),
        workers: profile_u64(detail, "workers")
            .or_else(|| profile_nonzero_u64(detail, "activeWorkers"))
            .or_else(|| profile_nonzero_u64(detail, "active"))
            .or_else(|| profile_u64(detail, "workerBudget"))
            .or_else(|| profile_u64(detail, "activeWorkers"))
            .or_else(|| profile_u64(detail, "active"))
            .unwrap_or(0) as u32,
        rows_processed,
        rows_total,
        rows_per_sec: profile_f64(detail, "rowsPerSec"),
        bytes_processed,
        bytes_total: profile_u64(detail, "bytesTotal"),
        mb_per_sec: profile_f64(detail, "mbPerSec"),
        warnings: profile_u64(detail, "warnings").unwrap_or(0) as u32,
        skipped: profile_u64(detail, "skipped").unwrap_or(0) as u32,
        failed: profile_u64(detail, "failed")
            .or_else(|| profile_u64(detail, "failures"))
            .unwrap_or(0) as u32,
    }
}
