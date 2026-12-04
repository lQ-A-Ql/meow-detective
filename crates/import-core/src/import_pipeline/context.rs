use std::sync::atomic::Ordering;

use persistence_sqlite::repositories::job_repo::JobRepo;

use crate::import_pipeline::options::JobOutcomeCounts;
use crate::import_pipeline::{emit, ImportJobOptions};
use crate::import_precheck;

pub fn source_import_operation_id(
    source_id: &domain::DataSourceId,
    job_id: &domain::JobId,
) -> String {
    format!("source-import:{}:{}", source_id.0, job_id.0)
}
pub(crate) struct ImportJobContext<'a> {
    pub conn: &'a rusqlite::Connection,
    pub source_conn: Option<&'a rusqlite::Connection>,
    pub case_id: &'a domain::CaseId,
    pub case_root: &'a std::path::Path,
    pub source_path: &'a str,
    pub job_id: &'a domain::JobId,
    pub options: ImportJobOptions<'a>,
    pub import_config: import_precheck::ImportSourceConfig,
    pub ds: Option<&'a domain::DataSource>,
    pub job_repo: JobRepo<'a>,
    pub counts: &'a mut JobOutcomeCounts,
    pub content_kind: ImportContentKind,
    pub profiler: Option<super::ImportProfiler>,
    pub runtime: Option<std::sync::Arc<evidence_access::source_runtime::SourceRuntime>>,
    pub generation_lease: Option<domain::structure::RevisionReadLease>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportContentKind {
    Filesystem,
    CephBlueStoreMetadata,
}

impl<'a> ImportJobContext<'a> {
    pub(crate) fn check_generation_current(&self) -> Result<(), transport::CommandError> {
        if self
            .generation_lease
            .as_ref()
            .is_some_and(|lease| !lease.is_current())
        {
            return Err(transport::CommandError::from_service_error(
                evidence_access::source_runtime::SourceInvalidated,
            ));
        }
        Ok(())
    }

    pub fn check_active(&self) -> Result<(), transport::CommandError> {
        evidence_core::reader::check_read_control(
            self.options.cancel_token,
            self.options.deadline_unix_ms,
        )
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::TimedOut => transport::CommandError::timeout(error.to_string()),
            std::io::ErrorKind::Interrupted => {
                transport::CommandError::cancelled(error.to_string())
            }
            _ => transport::CommandError::from_typed_service_error(error),
        })
    }

    pub fn cancel_requested(&self) -> bool {
        self.options.cancel_token.load(Ordering::Relaxed)
    }

    pub fn event_sink(&self) -> Option<&dyn emit::ImportEventSink> {
        self.options.event_sink
    }

    pub fn source_connection(&self) -> Result<&rusqlite::Connection, transport::CommandError> {
        self.source_conn.ok_or_else(|| {
            transport::CommandError::internal("source DB connection is not initialized")
        })
    }

    pub fn report_job_progress(
        &self,
        progress: u32,
        detail: &str,
    ) -> Result<(), transport::CommandError> {
        self.check_active()?;
        self.job_repo
            .update_progress(self.job_id, progress, detail)
            .map_err(transport::CommandError::from_service_error)?;
        if let Some(profiler) = &self.profiler {
            profiler
                .record_progress(&serde_json::json!({
                    "jobId": self.job_id.0,
                    "percent": progress,
                    "detail": detail,
                }))
                .map_err(transport::CommandError::from_typed_service_error)?;
        }
        emit::emit_job_progress(self.event_sink(), &self.job_id.0, progress, detail);
        Ok(())
    }
}
