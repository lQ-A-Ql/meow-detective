use std::{path::Path, sync::atomic::AtomicBool};

use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

use super::{
    super::RuntimeError,
    namespace_pages::NativeNamespacePages,
    namespace_result::{require_checkpoint, NativeNamespaceResult},
};

pub(super) fn seal(
    result: &mut NativeNamespaceResult,
    root: &Path,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), RuntimeError> {
    let seal = {
        let mut pages = NativeNamespacePages::new(result, root, cancel, deadline_unix_ms)?;
        while pages.next_page()?.is_some() {}
        pages.seal()?
    };
    result.coverage.manifest = Some(seal.coverage);
    result.records_sha256 = seal.records_sha256;
    result.pages_sha256 = seal.pages_sha256;
    result
        .coverage
        .validate()
        .map_err(|_| RuntimeError::InvalidOutput)?;
    Ok(())
}

pub(super) fn validate(
    result: &NativeNamespaceResult,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    cancel: &AtomicBool,
) -> Result<(), RuntimeError> {
    SourceRevisionRepo::new(connection).require_current(&result.capture.source)?;
    let (_, content) = SourceRevisionRepo::new(connection).current(
        &result.capture.source.case_id,
        &result.capture.source.source_id,
    )?;
    if content.acquisition_id != result.capture.acquisition_id {
        return Err(RuntimeError::InvalidOutput);
    }
    require_checkpoint(result, connection)?;
    validate_snapshot(result, root)?;
    let mut pages = result.pages(root, cancel)?;
    while pages.next_page()?.is_some() {}
    pages.finish()?;
    require_checkpoint(result, connection)
}

fn validate_snapshot(result: &NativeNamespaceResult, root: &Path) -> Result<(), RuntimeError> {
    let (query, root_id) = super::namespace_definition::query(&result.capture, &result.target, 1)?;
    let namespace = source_kernel::source_runtime::namespace_snapshot::FileNamespaceSnapshot::open(
        root,
        result.capture.source.clone(),
        query,
        root_id.as_deref(),
        result.page_bytes,
    )
    .map_err(super::namespace::snapshot_error)?;
    if namespace.snapshot_id() != result.checkpoint.snapshot_id
        || namespace.query_sha256() != result.checkpoint.query_sha256
        || result.coverage.query_sha256 != result.checkpoint.query_sha256
        || result.coverage.ordering_id != result.checkpoint.ordering_id
    {
        return Err(RuntimeError::InvalidOutput);
    }
    namespace
        .validate_current()
        .map_err(super::namespace::snapshot_error)
}
