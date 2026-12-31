use std::sync::atomic::Ordering;

use domain::{structure::SourceRevisionRef, CaseId, DataSourceId, DataSourcePlatform};
use persistence_source::SourceWriteSession;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;
use source_kernel::source_runtime::SourcePublicationLease;
use source_kernel::source_runtime::SourceReadScope;

use super::{NativeProcessingError, NativeProcessingKind, NativeProcessingRequest};

pub(super) struct ProcessingInput {
    pub source: SourceWriteSession,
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
    if request.case_conn.in_transaction() {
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
        .database_path()
        .ok_or(NativeProcessingError::SourceScope)?;
    if path.canonicalize()? != request.case_root.join("app.db").canonicalize()? {
        return Err(NativeProcessingError::SourceScope);
    }
    request
        .capture
        .validate()
        .map_err(|_| NativeProcessingError::InvalidRequest("capture"))?;
    let actual = source_kernel::source_runtime::binding_for_scope(&request.scope);
    if actual.capture() != &request.capture {
        return Err(NativeProcessingError::SourceScope);
    }
    let case_id = CaseId(request.capture.source.case_id.clone());
    let source_id = DataSourceId(request.capture.source.source_id.clone());
    let sources = DataSourceRepo::new(&*request.case_conn);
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
    if !request.kind.supports(platform) {
        return Err(NativeProcessingError::UnsupportedInput { kind: request.kind });
    }
    let revision = request.capture.source.clone();
    let scope = request.scope.clone();
    let source =
        SourceWriteSession::open_registered(&*request.case_conn, request.case_root, &source_id)?;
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

impl NativeProcessingKind {
    pub(crate) fn supports(self, platform: DataSourcePlatform) -> bool {
        match self {
            Self::Artifacts | Self::Plugins => {
                super::artifact_categories::artifact_extraction_categories(platform).is_some()
            }
            Self::Email => platform == DataSourcePlatform::Windows,
            Self::Android => cfg!(feature = "android") && platform == DataSourcePlatform::Android,
            Self::Graph | Self::Platform | Self::Search | Self::Timeline => true,
        }
    }
}
