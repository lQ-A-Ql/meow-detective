//! Desktop adapter for import pipeline events.

use app_services::import::ImportEventSink;
use domain::import::{ImportPhaseProgress, IndexCacheStatus, JobCancellation, PartialResult};
use domain::source_query::DataSourceSummary;
use import_core::application_events::ApplicationEventSink;
use tauri::AppHandle;

use crate::events::event_bridge;

mod processing;

#[derive(Clone)]
pub(crate) struct TauriImportEventSink {
    app: AppHandle,
    case_id: String,
    attempt: std::sync::Arc<std::sync::Mutex<Option<String>>>,
}

impl TauriImportEventSink {
    pub(crate) fn new(app: &AppHandle, case_id: &str) -> Self {
        Self {
            app: app.clone(),
            case_id: case_id.into(),
            attempt: std::sync::Arc::default(),
        }
    }
}

impl ApplicationEventSink for TauriImportEventSink {
    fn emit(
        &self,
        event: &import_core::application_events::ApplicationEvent,
    ) -> std::io::Result<()> {
        event_bridge::emit_event(&self.app, crate::events::codec::application(event))
            .map_err(std::io::Error::other)
    }
}

impl ImportEventSink for TauriImportEventSink {
    fn job_progress(&self, job_id: &str, progress: u32, detail: &str) {
        event_bridge::emit_job_progress(&self.app, &self.case_id, job_id, progress, detail);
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
            &self.case_id,
            job_id,
            current_partition,
            completed,
            total,
            partition_pct,
        );
    }

    fn data_source_imported(&self, case_id: &str, data_source: &DataSourceSummary, job_id: &str) {
        event_bridge::emit_data_source_imported(&self.app, case_id, data_source, job_id);
    }

    fn import_phase_progress(&self, progress: &ImportPhaseProgress) {
        event_bridge::emit_import_phase_progress(&self.app, progress);
    }

    fn import_partial_result(&self, result: &PartialResult) {
        event_bridge::emit_import_partial_result(&self.app, result);
    }

    fn cache_index_status(&self, status: &IndexCacheStatus) {
        event_bridge::emit_cache_index_status(&self.app, status);
    }

    fn job_cancellation(&self, cancellation: &JobCancellation) {
        event_bridge::emit_job_cancellation(&self.app, cancellation);
    }
}
