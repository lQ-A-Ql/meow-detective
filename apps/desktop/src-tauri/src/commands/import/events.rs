//! Desktop adapter for import pipeline events.

use app_services::import_pipeline::ImportEventSink;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use tauri::AppHandle;
use transport::dto::{
    DataSourceSummaryDto, ImportPhaseProgressDto, IndexCacheStatusDto, JobCancellationDto,
    PartialResultDto,
};

use crate::events::event_bridge;

mod processing;

#[derive(Clone)]
pub(crate) struct TauriImportEventSink {
    app: AppHandle,
    sequence: Arc<AtomicU64>,
}

impl TauriImportEventSink {
    pub(crate) fn new(app: &AppHandle) -> Self {
        Self {
            app: app.clone(),
            sequence: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl app_services::import_job_coordinator::ImportSubmissionEvents for TauriImportEventSink {
    fn created(&self, job: &domain::JobId, kind: &str) {
        event_bridge::emit_job_created(&self.app, &job.0, kind);
    }
}

impl ImportEventSink for TauriImportEventSink {
    fn task_progress(&self, progress: &transport::dto::TaskProgressDto) {
        let mut progress = progress.clone();
        progress.seq = self.sequence.fetch_add(1, Ordering::Relaxed) + 1;
        event_bridge::emit_task_progress(&self.app, &progress);
    }
    fn job_progress(&self, job_id: &str, progress: u32, detail: &str) {
        event_bridge::emit_job_progress(&self.app, job_id, progress, detail);
    }

    fn partition_progress(
        &self,
        job_id: &str,
        current_partition: &str,
        completed: u32,
        total: u32,
        partition_pct: u32,
    ) {
        event_bridge::emit_partition_progress(
            &self.app,
            job_id,
            current_partition,
            completed,
            total,
            partition_pct,
        );
    }

    fn data_source_imported(
        &self,
        case_id: &str,
        data_source: &DataSourceSummaryDto,
        job_id: &str,
    ) {
        event_bridge::emit_data_source_imported(&self.app, case_id, data_source, job_id);
    }

    fn import_phase_progress(&self, progress: &ImportPhaseProgressDto) {
        event_bridge::emit_import_phase_progress(&self.app, progress);
    }

    fn import_partial_result(&self, result: &PartialResultDto) {
        event_bridge::emit_import_partial_result(&self.app, result);
    }

    fn cache_index_status(&self, status: &IndexCacheStatusDto) {
        event_bridge::emit_cache_index_status(&self.app, status);
    }

    fn job_cancellation(&self, cancellation: &JobCancellationDto) {
        event_bridge::emit_job_cancellation(&self.app, cancellation);
    }
}
