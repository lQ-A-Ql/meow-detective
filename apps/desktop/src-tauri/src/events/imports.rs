use transport::{
    dto::{
        CancellationStateDto, ImportPhaseDto, ImportPhaseProgressDto, ImportPhaseStateDto,
        IndexCacheStatusDto, JobCancellationDto, PartialResultDto, PartialResultKindDto,
        PerformanceReportDto, ResultFreshnessDto,
    },
    proto::meow::events::imports::v1 as wire,
};

pub(super) fn phase(value: &ImportPhaseProgressDto) -> wire::ImportPhaseProgress {
    let metrics = &value.metrics;
    wire::ImportPhaseProgress {
        job_id: value.job_id.clone(),
        case_id: value.case_id.clone(),
        data_source_id: value.data_source_id.clone(),
        phase: match value.phase {
            ImportPhaseDto::Queued => wire::ImportPhase::Queued,
            ImportPhaseDto::Attach => wire::ImportPhase::Attach,
            ImportPhaseDto::Probe => wire::ImportPhase::Probe,
            ImportPhaseDto::Enumerate => wire::ImportPhase::Enumerate,
            ImportPhaseDto::MergeEnumeration => wire::ImportPhase::MergeEnumeration,
            ImportPhaseDto::Analyze => wire::ImportPhase::Analyze,
            ImportPhaseDto::MergeAnalysis => wire::ImportPhase::MergeAnalysis,
            ImportPhaseDto::HashEvidence => wire::ImportPhase::HashEvidence,
            ImportPhaseDto::BuildIndexes => wire::ImportPhase::BuildIndexes,
            ImportPhaseDto::Timeline => wire::ImportPhase::Timeline,
            ImportPhaseDto::Checkpoint => wire::ImportPhase::Checkpoint,
            ImportPhaseDto::PostReady => wire::ImportPhase::PostReady,
            ImportPhaseDto::Finalize => wire::ImportPhase::Finalize,
        } as i32,
        state: match value.state {
            ImportPhaseStateDto::Pending => wire::ImportPhaseState::Pending,
            ImportPhaseStateDto::Running => wire::ImportPhaseState::Running,
            ImportPhaseStateDto::Completed => wire::ImportPhaseState::Completed,
            ImportPhaseStateDto::Skipped => wire::ImportPhaseState::Skipped,
            ImportPhaseStateDto::Cancelling => wire::ImportPhaseState::Cancelling,
            ImportPhaseStateDto::Cancelled => wire::ImportPhaseState::Cancelled,
            ImportPhaseStateDto::Failed => wire::ImportPhaseState::Failed,
            ImportPhaseStateDto::Partial => wire::ImportPhaseState::Partial,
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

pub(super) fn partial(value: &PartialResultDto) -> wire::PartialResult {
    wire::PartialResult {
        kind: match value.kind {
            PartialResultKindDto::FileTree => wire::PartialResultKind::FileTree,
            PartialResultKindDto::FileRows => wire::PartialResultKind::FileRows,
            PartialResultKindDto::Partition => wire::PartialResultKind::Partition,
            PartialResultKindDto::TimelineEvents => wire::PartialResultKind::TimelineEvents,
            PartialResultKindDto::TimelineBuckets => wire::PartialResultKind::TimelineBuckets,
            PartialResultKindDto::ArtifactFamily => wire::PartialResultKind::ArtifactFamily,
            PartialResultKindDto::SearchIndex => wire::PartialResultKind::SearchIndex,
            PartialResultKindDto::EvidenceHash => wire::PartialResultKind::EvidenceHash,
        } as i32,
        scope_id: value.scope_id.clone(),
        ready_count: value.ready_count,
        total_estimate: value.total_estimate,
        query_key: value.query_key.clone(),
        freshness: match value.freshness {
            ResultFreshnessDto::Ready => wire::ResultFreshness::Ready,
            ResultFreshnessDto::Partial => wire::ResultFreshness::Partial,
            ResultFreshnessDto::Deferred => wire::ResultFreshness::Deferred,
            ResultFreshnessDto::Stale => wire::ResultFreshness::Stale,
            ResultFreshnessDto::Invalidated => wire::ResultFreshness::Invalidated,
        } as i32,
    }
}

pub(super) fn cancellation(value: &JobCancellationDto) -> wire::JobCancellation {
    wire::JobCancellation {
        job_id: value.job_id.clone(),
        requested_at: value.requested_at.clone(),
        acknowledged_at: value.acknowledged_at.clone(),
        state: match value.state {
            CancellationStateDto::NotRequested => wire::CancellationState::NotRequested,
            CancellationStateDto::Requested => wire::CancellationState::Requested,
            CancellationStateDto::Acknowledged => wire::CancellationState::Acknowledged,
            CancellationStateDto::Draining => wire::CancellationState::Draining,
            CancellationStateDto::Cancelled => wire::CancellationState::Cancelled,
            CancellationStateDto::TimedOut => wire::CancellationState::TimedOut,
        } as i32,
        safe_to_close: value.safe_to_close,
        detail: value.detail.clone(),
    }
}

pub(super) fn cache(value: &IndexCacheStatusDto) -> wire::IndexCacheStatus {
    wire::IndexCacheStatus {
        cache_key: value.cache_key.clone(),
        state: value.state.clone(),
        indexed_count: value.indexed_count,
        total_count: value.total_count,
        updated_at: value.updated_at.clone(),
        message: value.message.clone(),
    }
}

pub(super) fn performance(value: &PerformanceReportDto) -> wire::PerformanceReport {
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
