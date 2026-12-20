use domain::import::{
    ImportPhase, ImportPhaseMetrics, ImportPhaseProgress, ImportPhaseState, PartialResult,
};

use crate::import_pipeline::context::ImportJobContext;
use crate::import_pipeline::emit::ImportEventSink;

struct ImportProgressIdentity<'a> {
    job_id: &'a domain::JobId,
    case_id: &'a domain::CaseId,
    data_source_id: Option<&'a domain::DataSourceId>,
}

pub(crate) fn emit_phase_profile(
    ctx: &ImportJobContext<'_>,
    data_source_id: Option<&domain::DataSourceId>,
    progress: u32,
    detail: String,
    (phase, state): (ImportPhase, ImportPhaseState),
    metrics: ImportPhaseMetrics,
    partial_results: Vec<PartialResult>,
) {
    tracing::info!("Import profile for {}: {}", ctx.job_id.0, detail);
    let cancel_requested = ctx.cancel_requested();
    let state = if cancel_requested {
        ImportPhaseState::Cancelling
    } else {
        state
    };
    let phase_progress = build_phase_progress(
        ImportProgressIdentity {
            job_id: ctx.job_id,
            case_id: ctx.case_id,
            data_source_id,
        },
        progress,
        detail,
        cancel_requested,
        (phase, state),
        metrics,
    );
    let phase_progress = ImportPhaseProgress {
        partial_results,
        ..phase_progress
    };
    emit_progress(ctx.event_sink(), &phase_progress);
}

pub(crate) fn emit_timed_phase_profile(
    ctx: &ImportJobContext<'_>,
    phase: ImportPhase,
    state: ImportPhaseState,
    percent: u32,
    elapsed: std::time::Duration,
    detail: String,
    mut metrics: ImportPhaseMetrics,
) -> Result<(), crate::native_catalog_service::NativeCatalogError> {
    metrics.elapsed_ms = Some(super::elapsed_ms(elapsed));
    let progress = build_phase_progress(
        ImportProgressIdentity {
            job_id: ctx.job_id,
            case_id: ctx.case_id,
            data_source_id: ctx.ds.map(|source| &source.id),
        },
        percent,
        detail,
        ctx.cancel_requested(),
        (phase, state),
        metrics,
    );
    if let Some(profiler) = &ctx.profiler {
        profiler.record_progress(&progress)?;
    }
    emit_progress(ctx.event_sink(), &progress);
    Ok(())
}

fn emit_progress(event_sink: Option<&dyn ImportEventSink>, phase_progress: &ImportPhaseProgress) {
    crate::import_pipeline::emit::emit_import_phase_progress(event_sink, phase_progress);
    for result in &phase_progress.partial_results {
        crate::import_pipeline::emit::emit_import_partial_result(event_sink, result);
    }
    crate::import_pipeline::emit::emit_job_progress(
        event_sink,
        &phase_progress.job_id,
        phase_progress.percent,
        &phase_progress.detail,
    );
}

fn build_phase_progress(
    identity: ImportProgressIdentity<'_>,
    progress: u32,
    detail: String,
    cancel_requested: bool,
    (phase, state): (ImportPhase, ImportPhaseState),
    metrics: ImportPhaseMetrics,
) -> ImportPhaseProgress {
    ImportPhaseProgress {
        job_id: identity.job_id.0.clone(),
        case_id: identity.case_id.0.clone(),
        data_source_id: identity.data_source_id.map(|id| id.0.clone()),
        phase,
        state,
        percent: progress.min(99),
        detail,
        metrics,
        partial_results: Vec::new(),
        cancellable: progress < 99,
        cancel_requested,
    }
}

pub(crate) fn phase_metrics(elapsed_ms: Option<u64>, rss_mb: u64) -> ImportPhaseMetrics {
    ImportPhaseMetrics {
        elapsed_ms,
        rss_mb,
        workers: 0,
        rows_processed: 0,
        rows_total: None,
        rows_per_sec: None,
        bytes_processed: 0,
        bytes_total: None,
        mb_per_sec: None,
        warnings: 0,
        skipped: 0,
        failed: 0,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/import_pipeline/profile_progress.rs"]
mod tests;
