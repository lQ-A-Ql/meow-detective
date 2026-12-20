use std::sync::atomic::Ordering;

use persistence_source::SourceWriteSession;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::CaseWriteSession;

use crate::import_pipeline::options::JobOutcomeCounts;
use crate::import_pipeline::{emit, ImportJobOptions};
use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
use evidence_access::datasource_service::ImportSourceConfig;

pub fn source_import_operation_id(
    source_id: &domain::DataSourceId,
    job_id: &domain::JobId,
) -> String {
    format!("source-import:{}:{}", source_id.0, job_id.0)
}
pub(crate) struct ImportJobContext<'a> {
    pub conn: &'a mut CaseWriteSession,
    pub source_conn: Option<&'a mut SourceWriteSession>,
    pub case_id: &'a domain::CaseId,
    pub case_root: &'a std::path::Path,
    pub source_path: &'a str,
    pub job_id: &'a domain::JobId,
    pub options: ImportJobOptions<'a>,
    pub import_config: ImportSourceConfig,
    pub ds: Option<&'a domain::DataSource>,
    pub counts: &'a mut JobOutcomeCounts,
    pub content_kind: ImportContentKind,
    pub profiler: Option<super::ImportProfiler>,
    pub runtime: Option<std::sync::Arc<evidence_access::source_runtime::SourceRuntime>>,
    pub generation_lease: Option<domain::structure::RevisionReadLease>,
    pub initial_catalog: bool,
    /// One immutable task owner, captured before factory metadata parsing.
    pub resource_pool: source_kernel::resources::ResourcePool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportContentKind {
    Filesystem,
    CephBlueStoreMetadata,
}

impl<'a> ImportJobContext<'a> {
    pub(crate) fn check_generation_current(&self) -> Result<(), CatalogBuildError> {
        if self
            .generation_lease
            .as_ref()
            .is_some_and(|lease| !lease.is_current())
        {
            return Err(CatalogBuildError::SourceChanged);
        }
        Ok(())
    }

    pub fn check_active(&self) -> Result<(), CatalogBuildError> {
        Ok(evidence_core::reader::check_read_control(
            self.options.cancel_token,
            self.options.deadline_unix_ms,
        )?)
    }

    pub fn cancel_requested(&self) -> bool {
        self.options.cancel_token.load(Ordering::Relaxed)
    }

    pub fn event_sink(&self) -> Option<&dyn emit::ImportEventSink> {
        self.options.event_sink
    }

    pub fn source_connection(&self) -> Result<&SourceWriteSession, CatalogBuildError> {
        self.source_conn
            .as_deref()
            .ok_or(CatalogBuildError::SourceConnectionMissing)
    }

    pub fn source_connection_mut(&mut self) -> Result<&mut SourceWriteSession, CatalogBuildError> {
        self.source_conn
            .as_deref_mut()
            .ok_or(CatalogBuildError::SourceConnectionMissing)
    }

    pub fn report_job_progress(
        &self,
        progress: u32,
        detail: &str,
    ) -> Result<(), CatalogBuildError> {
        self.check_active()?;
        JobRepo::new(&*self.conn).update_progress(self.job_id, progress, detail)?;
        if let Some(profiler) = &self.profiler {
            profiler.record_progress(&serde_json::json!({
                "jobId": self.job_id.0,
                "percent": progress,
                "detail": detail,
            }))?;
        }
        emit::emit_job_progress(self.event_sink(), &self.job_id.0, progress, detail);
        Ok(())
    }
}
