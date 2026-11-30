use std::sync::Arc;

use domain::{CaseId, DataSourceKind, FileEntryId};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use rusqlite::Connection;

use super::{ImportAnalysisOptions, PostImportPipelineOptions};
use evidence_access::file_service;

pub(super) enum AnalysisSourceReader {
    Host(file_service::FileHeaderReadCache),
    Derived(Box<file_service::SourceReadSession>),
}

impl AnalysisSourceReader {
    pub(super) fn for_options(
        options: &ImportAnalysisOptions,
        derived_runtime: Option<Arc<ceph_reconstruction::ceph_reconstruction::DerivedRbdRuntime>>,
    ) -> Result<Self, file_service::FileServiceError> {
        if let Some(resolver) = &options.bound_readers {
            return Ok(Self::Host(
                file_service::FileHeaderReadCache::with_bound_readers(
                    options.case_id.clone(),
                    options.data_source_id.clone(),
                    resolver.clone(),
                ),
            ));
        }
        Ok(match derived_runtime {
            Some(runtime) => Self::Derived(Box::new(
                file_service::SourceReadSession::open(
                    &options.case_root,
                    &CaseId(options.case_id.clone()),
                    &options.data_source_id,
                )?
                .configured(|context| {
                    context.with_derived_rbd_runtime(Arc::new(runtime.for_worker()?))
                })?,
            )),
            None => Self::Host(file_service::FileHeaderReadCache::new(
                options.case_id.clone(),
            )),
        })
    }

    pub(super) fn read_file_header_by_id(
        &mut self,
        conn: &Connection,
        file_id: &FileEntryId,
        max_bytes: usize,
    ) -> Result<Vec<u8>, file_service::FileServiceError> {
        match self {
            Self::Host(cache) => cache.read_file_header_by_id(conn, file_id, max_bytes),
            Self::Derived(session) => {
                session.with_context(|context| context.read_file_header_by_id(file_id, max_bytes))
            }
        }
    }
}

pub(super) fn prepare_derived_runtime(
    options: &PostImportPipelineOptions,
) -> Result<Option<Arc<ceph_reconstruction::ceph_reconstruction::DerivedRbdRuntime>>, String> {
    prepare_derived_runtime_for_source(
        &options.case_root,
        &options.db_path,
        &options.case_id,
        &options.data_source_id,
        options.enable_content_extraction || options.enable_text_indexing,
    )
}

pub(super) fn prepare_derived_runtime_for_source(
    case_root: &std::path::Path,
    db_path: &std::path::Path,
    case_id: &str,
    data_source_id: &domain::DataSourceId,
    content_required: bool,
) -> Result<Option<Arc<ceph_reconstruction::ceph_reconstruction::DerivedRbdRuntime>>, String> {
    if !content_required {
        return Ok(None);
    }
    let source_conn = persistence_source::control::opening::open_source_database_read_only(db_path)
        .map_err(|error| format!("Open analysis source database: {error}"))?;
    let source_kind = DataSourceRepo::new(&source_conn)
        .source_kind(data_source_id)
        .map_err(|error| format!("Resolve analysis source kind: {error}"))?;
    if source_kind != DataSourceKind::CephRbd {
        return Ok(None);
    }

    let case_conn = source_kernel::connection::open_existing_case_db(&case_root.join("app.db"))
        .map_err(|error| format!("Open case database for derived analysis: {error}"))?;
    ceph_reconstruction::ceph_reconstruction::build_derived_rbd_runtime(
        &case_conn,
        case_root,
        &CaseId(case_id.to_string()),
        data_source_id,
    )
    .map(Arc::new)
    .map(Some)
    .map_err(|error| format!("Prepare derived RBD analysis runtime: {error}"))
}
