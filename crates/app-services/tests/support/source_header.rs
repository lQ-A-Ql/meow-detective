use domain::{CaseId, DataSourceId, FileEntryId};
use evidence_access::file_service::{FileServiceError, SourceReadSession};
use persistence_sqlite::{repositories::SourceRevisionRepo, CaseReadAccess};
use std::path::Path;

pub(super) fn read(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    file: &FileEntryId,
    max_bytes: usize,
) -> Result<Vec<u8>, FileServiceError> {
    let (revision, _) = SourceRevisionRepo::new(connection).current(&case.0, &source.0)?;
    let scope =
        evidence_access::source_runtime::acquire_catalog_scope(connection, root, &revision)?;
    SourceReadSession::open_bound(root, scope)?
        .with_context(|context| context.read_file_header_by_id(file, max_bytes))
}
