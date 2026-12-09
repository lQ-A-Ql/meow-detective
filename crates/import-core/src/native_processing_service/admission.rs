use std::sync::atomic::Ordering;

use domain::{structure::SourceRevisionRef, CaseId, DataSourceId, DataSourcePlatform};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use source_kernel::source_runtime::{lease::SourcePublicationLease, read_scope::SourceReadScope};

use super::{NativeProcessingError, NativeProcessingKind, NativeProcessingRequest};

pub(super) struct ProcessingInput {
    pub source: rusqlite::Connection,
    pub case_id: CaseId,
    pub source_id: DataSourceId,
    pub revision: SourceRevisionRef,
    pub platform: DataSourcePlatform,
    pub scope: SourceReadScope,
    pub publication: SourcePublicationLease,
}

pub(super) fn check_cancel(
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), NativeProcessingError> {
    if cancel.load(Ordering::Acquire) {
        return Err(NativeProcessingError::Cancelled);
    }
    Ok(())
}

pub(super) fn open(
    request: &NativeProcessingRequest<'_>,
) -> Result<ProcessingInput, NativeProcessingError> {
    check_cancel(&request.cancel)?;
    if !request.case_conn.is_autocommit() {
        return Err(NativeProcessingError::ActiveTransaction);
    }
    if request.run_id.trim().is_empty()
        || request.run_id.len() > 512
        || request.run_id.chars().any(char::is_control)
    {
        return Err(NativeProcessingError::InvalidRequest("run_id"));
    }
    if request.max_workers == Some(0) {
        return Err(NativeProcessingError::InvalidRequest("max_workers"));
    }
    let path = request
        .case_conn
        .path()
        .ok_or(NativeProcessingError::SourceScope)?;
    if std::path::Path::new(path).canonicalize()?
        != request.case_root.join("app.db").canonicalize()?
    {
        return Err(NativeProcessingError::SourceScope);
    }
    request
        .capture
        .validate()
        .map_err(|_| NativeProcessingError::InvalidRequest("capture"))?;
    let actual = source_kernel::source_runtime::read_scope::binding_for_scope(&request.scope);
    if actual.capture() != &request.capture {
        return Err(NativeProcessingError::SourceScope);
    }
    let case_id = CaseId(request.capture.source.case_id.clone());
    let source_id = DataSourceId(request.capture.source.source_id.clone());
    let sources = DataSourceRepo::new(request.case_conn);
    if sources.case_id(&source_id)? != case_id {
        return Err(NativeProcessingError::SourceScope);
    }
    let storage = sources
        .find_storage(&source_id)?
        .ok_or(NativeProcessingError::CatalogUnavailable)?;
    if storage.import_state != "ready" {
        return Err(NativeProcessingError::CatalogUnavailable);
    }
    let platform = DataSourcePlatform::from_storage_str(Some(&storage.platform))?;
    admit_kind(request.kind, platform)?;
    let revision = request.capture.source.clone();
    let scope = request.scope.clone();
    let source = persistence_source::control::open_registered_source_db(
        request.case_conn,
        request.case_root,
        &source_id,
    )?;
    let publication = SourcePublicationLease::acquire_verified_scope(scope.clone())?;
    publication.bind_pool(request.run_budget.clone());
    check_cancel(&request.cancel)?;
    Ok(ProcessingInput {
        source,
        case_id,
        source_id,
        revision,
        platform,
        scope,
        publication,
    })
}

fn admit_kind(
    kind: NativeProcessingKind,
    platform: DataSourcePlatform,
) -> Result<(), NativeProcessingError> {
    let admitted = match kind {
        NativeProcessingKind::Artifacts | NativeProcessingKind::Plugins => {
            matches!(
                platform,
                DataSourcePlatform::Windows | DataSourcePlatform::Linux
            )
        }
        NativeProcessingKind::Email => platform == DataSourcePlatform::Windows,
        NativeProcessingKind::Android => platform == DataSourcePlatform::Android,
        NativeProcessingKind::Graph
        | NativeProcessingKind::Platform
        | NativeProcessingKind::Search
        | NativeProcessingKind::Timeline => true,
    };
    if !admitted {
        return Err(NativeProcessingError::UnsupportedInput { kind });
    }
    Ok(())
}
