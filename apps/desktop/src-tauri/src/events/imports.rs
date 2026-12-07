use domain::import::{
    CancellationState, ImportPhase, ImportPhaseProgress, ImportPhaseState, IndexCacheStatus,
    JobCancellation, PartialResult, PartialResultKind, PerformanceReport, ResultFreshness,
};
use transport::proto::meow::events::imports::v1 as wire;

pub(super) fn phase(value: &ImportPhaseProgress) -> wire::ImportPhaseProgress {
    let metrics = &value.metrics;
    wire::ImportPhaseProgress {
        job_id: value.job_id.clone(),
        case_id: value.case_id.clone(),
        data_source_id: value.data_source_id.clone(),
        phase: match value.phase {
            ImportPhase::Queued => wire::ImportPhase::Queued,
            ImportPhase::Attach => wire::ImportPhase::Attach,
            ImportPhase::Probe => wire::ImportPhase::Probe,
            ImportPhase::Enumerate => wire::ImportPhase::Enumerate,
            ImportPhase::MergeEnumeration => wire::ImportPhase::MergeEnumeration,
            ImportPhase::Analyze => wire::ImportPhase::Analyze,
            ImportPhase::MergeAnalysis => wire::ImportPhase::MergeAnalysis,
            ImportPhase::HashEvidence => wire::ImportPhase::HashEvidence,
            ImportPhase::BuildIndexes => wire::ImportPhase::BuildIndexes,
            ImportPhase::Timeline => wire::ImportPhase::Timeline,
            ImportPhase::Checkpoint => wire::ImportPhase::Checkpoint,
            ImportPhase::PostReady => wire::ImportPhase::PostReady,
            ImportPhase::Finalize => wire::ImportPhase::Finalize,
        } as i32,
        state: match value.state {
            ImportPhaseState::Pending => wire::ImportPhaseState::Pending,
            ImportPhaseState::Running => wire::ImportPhaseState::Running,
            ImportPhaseState::Completed => wire::ImportPhaseState::Completed,
            ImportPhaseState::Skipped => wire::ImportPhaseState::Skipped,
            ImportPhaseState::Cancelling => wire::ImportPhaseState::Cancelling,
            ImportPhaseState::Cancelled => wire::ImportPhaseState::Cancelled,
            ImportPhaseState::Failed => wire::ImportPhaseState::Failed,
            ImportPhaseState::Partial => wire::ImportPhaseState::Partial,
        } as i32,
        percent: value.percent,
        detail: value.detail.clone(),
        metrics: Some(wire::ImportPhaseMetrics {
            elapsed_ms: metrics.elapsed_ms,
            rss_mb: metrics.rss_mb,
            workers: metrics.workers,
            rows_processed: metrics.rows_processed,
            rows_total: metrics.rows_total,
            rows_per_sec: metrics.rows_per_sec,
            bytes_processed: metrics.bytes_processed,
            bytes_total: metrics.bytes_total,
            mb_per_sec: metrics.mb_per_sec,
            warnings: metrics.warnings,
            skipped: metrics.skipped,
            failed: metrics.failed,
        }),
        partial_results: value.partial_results.iter().map(partial).collect(),
        cancellable: value.cancellable,
        cancel_requested: value.cancel_requested,
    }
}

pub(super) fn partial(value: &PartialResult) -> wire::PartialResult {
    wire::PartialResult {
        kind: match value.kind {
            PartialResultKind::FileTree => wire::PartialResultKind::FileTree,
            PartialResultKind::FileRows => wire::PartialResultKind::FileRows,
            PartialResultKind::Partition => wire::PartialResultKind::Partition,
            PartialResultKind::TimelineEvents => wire::PartialResultKind::TimelineEvents,
            PartialResultKind::TimelineBuckets => wire::PartialResultKind::TimelineBuckets,
            PartialResultKind::ArtifactFamily => wire::PartialResultKind::ArtifactFamily,
            PartialResultKind::SearchIndex => wire::PartialResultKind::SearchIndex,
            PartialResultKind::EvidenceHash => wire::PartialResultKind::EvidenceHash,
        } as i32,
        scope_id: value.scope_id.clone(),
        ready_count: value.ready_count,
        total_estimate: value.total_estimate,
        query_key: value.query_key.clone(),
        freshness: match value.freshness {
            ResultFreshness::Ready => wire::ResultFreshness::Ready,
            ResultFreshness::Partial => wire::ResultFreshness::Partial,
            ResultFreshness::Deferred => wire::ResultFreshness::Deferred,
            ResultFreshness::Stale => wire::ResultFreshness::Stale,
            ResultFreshness::Invalidated => wire::ResultFreshness::Invalidated,
        } as i32,
    }
}

pub(super) fn cancellation(value: &JobCancellation) -> wire::JobCancellation {
    wire::JobCancellation {
        job_id: value.job_id.clone(),
        requested_at: value.requested_at.clone(),
        acknowledged_at: value.acknowledged_at.clone(),
        state: match value.state {
            CancellationState::NotRequested => wire::CancellationState::NotRequested,
            CancellationState::Requested => wire::CancellationState::Requested,
            CancellationState::Acknowledged => wire::CancellationState::Acknowledged,
            CancellationState::Draining => wire::CancellationState::Draining,
            CancellationState::Cancelled => wire::CancellationState::Cancelled,
            CancellationState::TimedOut => wire::CancellationState::TimedOut,
        } as i32,
        safe_to_close: value.safe_to_close,
        detail: value.detail.clone(),
    }
}

pub(super) fn cache(value: &IndexCacheStatus) -> wire::IndexCacheStatus {
    wire::IndexCacheStatus {
        cache_key: value.cache_key.clone(),
        state: value.state.clone(),
        indexed_count: value.indexed_count,
        total_count: value.total_count,
        updated_at: value.updated_at.clone(),
        message: value.message.clone(),
    }
}

pub(super) fn performance(value: &PerformanceReport) -> wire::PerformanceReport {
    wire::PerformanceReport {
        summary: Some(wire::PerformanceReportSummary {
            report_id: value.summary.report_id.clone(),
            job_id: value.summary.job_id.clone(),
            generated_at: value.summary.generated_at.clone(),
            elapsed_ms: value.summary.elapsed_ms,
            peak_memory_bytes: value.summary.peak_memory_bytes,
            summary: value.summary.summary.clone(),
        }),
        metrics: value
            .metrics
            .iter()
            .map(|metric| wire::PerformanceMetric {
                key: metric.key.clone(),
                value: metric.value,
                unit: metric.unit.clone(),
            })
            .collect(),
    }
}
