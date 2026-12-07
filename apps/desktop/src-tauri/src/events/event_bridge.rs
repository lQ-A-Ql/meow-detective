use domain::source_query::DataSourceSummary;
use tauri::{AppHandle, Manager};
use transport::{
    dto::{
        AnalysisExtractionPhaseDto, AnalysisExtractionProgressDto, FileExtractionProgressDto,
        ImportPhaseProgressDto, IndexCacheStatusDto, JobCancellationDto, PartialResultDto,
        PerformanceReportDto,
    },
    proto::meow::events::{
        lifecycle::v1 as life,
        v1::{event_frame::Payload, EventFrame},
    },
};

pub(crate) fn emit_event(app: &AppHandle, payload: Payload) -> tauri::Result<()> {
    app.state::<super::streams::EventStreams>()
        .send(EventFrame {
            event_id: uuid::Uuid::new_v4().to_string(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            payload: Some(payload),
        })
}

fn publish(app: &AppHandle, payload: Payload) {
    if let Err(error) = emit_event(app, payload) {
        tracing::warn!(%error, "Failed to send application event");
    }
}

pub fn emit_case_opened(app: &AppHandle, case_id: &str, case_name: &str) {
    publish(
        app,
        Payload::CaseOpened(life::CaseOpened {
            case_id: case_id.into(),
            case_name: case_name.into(),
        }),
    );
}

pub fn emit_case_closed(app: &AppHandle, case_id: &str) {
    publish(
        app,
        Payload::CaseClosed(life::CaseClosed {
            case_id: case_id.into(),
        }),
    );
}

fn job(case_id: &str, job_id: &str, detail: &str) -> life::JobMessage {
    life::JobMessage {
        job_id: job_id.into(),
        detail: detail.into(),
        case_id: case_id.into(),
    }
}

pub fn emit_job_created(app: &AppHandle, case_id: &str, job_id: &str, name: &str) {
    publish(app, Payload::JobCreated(job(case_id, job_id, name)));
}

pub fn emit_job_started(app: &AppHandle, case_id: &str, job_id: &str, detail: &str) {
    publish(app, Payload::JobStarted(job(case_id, job_id, detail)));
}

pub fn emit_job_progress(
    app: &AppHandle,
    case_id: &str,
    job_id: &str,
    progress: u32,
    detail: &str,
) {
    publish(
        app,
        Payload::JobProgress(life::JobProgress {
            job_id: job_id.into(),
            progress,
            detail: detail.into(),
            case_id: case_id.into(),
        }),
    );
}

pub fn emit_job_completed(app: &AppHandle, case_id: &str, job_id: &str, message: &str) {
    publish(app, Payload::JobCompleted(job(case_id, job_id, message)));
}

pub fn emit_job_failed(app: &AppHandle, case_id: &str, job_id: &str, error: &str) {
    publish(app, Payload::JobFailed(job(case_id, job_id, error)));
}

pub fn emit_job_cancelled(app: &AppHandle, case_id: &str, job_id: &str, reason: &str) {
    publish(app, Payload::JobCancelled(job(case_id, job_id, reason)));
}

pub fn emit_job_cancellation(app: &AppHandle, value: &JobCancellationDto) {
    publish(
        app,
        Payload::JobCancellation(super::imports::cancellation(value)),
    );
}

pub fn emit_analysis_extraction_progress(app: &AppHandle, value: &AnalysisExtractionProgressDto) {
    publish(
        app,
        Payload::AnalysisExtractionProgress(super::analysis::extraction(value)),
    );
}

pub fn emit_file_extraction_progress(app: &AppHandle, value: &FileExtractionProgressDto) {
    publish(
        app,
        Payload::FileExtractProgress(super::analysis::file(value)),
    );
}

pub fn emit_analysis_extraction_failed(
    app: &AppHandle,
    run_id: &str,
    case_id: &str,
    data_source_id: &str,
    category: &str,
    detail: &str,
) {
    emit_analysis_extraction_progress(
        app,
        &AnalysisExtractionProgressDto {
            run_id: run_id.into(),
            case_id: case_id.into(),
            data_source_id: data_source_id.into(),
            category: category.into(),
            label: category.into(),
            phase: AnalysisExtractionPhaseDto::Failed,
            total_candidates: 0,
            processed_candidates: 0,
            structured_candidates: 0,
            unsupported_candidates: 0,
            text_fallback_candidates: 0,
            warning_candidates: 1,
            checkpoint_hit_count: 0,
            artifact_count: 0,
            timeline_event_count: 0,
            current_path: None,
            detail: detail.into(),
            work: None,
        },
    );
}

pub fn emit_data_source_imported(
    app: &AppHandle,
    case_id: &str,
    data_source: &DataSourceSummary,
    job_id: &str,
) {
    crate::cache_invalidation::clear_preview_caches_for_source(app, case_id, &data_source.id);
    publish(
        app,
        Payload::DataSourceImported(life::SourceImported {
            case_id: case_id.into(),
            data_source_id: data_source.id.clone(),
            name: data_source.name.clone(),
            kind: data_source.kind.clone(),
            job_id: job_id.into(),
        }),
    );
}

pub fn emit_artifact_added(app: &AppHandle, artifact_id: &str, artifact_type: &str) {
    publish(
        app,
        Payload::ArtifactAdded(life::ArtifactAdded {
            artifact_id: artifact_id.into(),
            artifact_type: artifact_type.into(),
        }),
    );
}

pub fn emit_partition_progress(
    app: &AppHandle,
    case_id: &str,
    job_id: &str,
    current_partition: &str,
    completed: u32,
    total: u32,
    partition_pct: u32,
) {
    publish(
        app,
        Payload::PartitionProgress(life::PartitionProgress {
            job_id: job_id.into(),
            current_partition: current_partition.into(),
            completed_partitions: completed,
            total_partitions: total,
            partition_progress: partition_pct,
            case_id: case_id.into(),
        }),
    );
}

pub fn emit_import_phase_progress(app: &AppHandle, value: &ImportPhaseProgressDto) {
    publish(
        app,
        Payload::ImportPhaseProgress(super::imports::phase(value)),
    );
}

pub fn emit_import_partial_result(app: &AppHandle, value: &PartialResultDto) {
    publish(
        app,
        Payload::ImportPartialResult(super::imports::partial(value)),
    );
}

pub fn emit_cache_index_status(app: &AppHandle, value: &IndexCacheStatusDto) {
    publish(app, Payload::CacheIndexStatus(super::imports::cache(value)));
}

pub fn emit_performance_report_ready(app: &AppHandle, value: &PerformanceReportDto) {
    publish(
        app,
        Payload::PerformanceReportReady(super::imports::performance(value)),
    );
}
