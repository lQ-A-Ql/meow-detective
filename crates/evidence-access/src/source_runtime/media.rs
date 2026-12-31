//! Shared read-only source-scope acquisition and bounded reader opening for
//! block-level media (raw/E01, Ceph RBD, nested ranges, and derived scopes).

use std::path::Path;

use domain::{
    error::{ErrorCategory, ServiceErrorCategory},
    structure::SourceRevisionRef,
    CaseId, DataSource, DataSourceId, DataSourceKind,
};
use evidence_core::{EvidenceReader, EvidenceReaderFactory};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;
use source_kernel::source_runtime::SourceReadScope;

#[derive(Debug, thiserror::Error)]
pub enum SourceMediaError {
    #[error("database error: {0}")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("source metadata could not be read: {0}")]
    Io(#[from] std::io::Error),
    #[error("evidence reader could not be opened: {0}")]
    Reader(String),
}

impl ServiceErrorCategory for SourceMediaError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::Database(_) | Self::Io(_) | Self::Reader(_) => ErrorCategory::Io,
        }
    }
}

/// Acquire a validated read scope for a registered media source (including its
/// registered dependency snapshots).
pub fn media_source_scope(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    reference: &SourceRevisionRef,
) -> Result<SourceReadScope, SourceMediaError> {
    let scope = crate::structure_access::acquire_registered_scope(conn, root, reference)
        .map_err(|error| SourceMediaError::Reader(error.to_string()))?;
    for dependency in scope.dependencies() {
        let id = DataSourceId(dependency.source_id.clone());
        if matches!(
            DataSourceRepo::new(conn).source_kind(&id)?,
            DataSourceKind::Raw | DataSourceKind::E01
        ) {
            let (content, _permit) =
                crate::source_runtime::content::load_registered_content(conn, root, dependency)?;
            content.snapshot.validate()?;
        }
    }
    scope.validate_full()?;
    Ok(scope)
}

/// Acquire the read scope for either a direct catalog disk image (Raw/E01) or
/// a derived/registered block media source.
pub fn catalog_scope(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    reference: &SourceRevisionRef,
) -> Result<SourceReadScope, SourceMediaError> {
    let kind = DataSourceRepo::new(conn).source_kind(&DataSourceId(reference.source_id.clone()))?;
    if matches!(kind, DataSourceKind::Raw | DataSourceKind::E01) {
        return Ok(crate::source_runtime::content::acquire_catalog_scope(
            conn, root, reference,
        )?);
    }
    media_source_scope(conn, root, reference)
}

/// Open a read-only, scope-bounded [`EvidenceReader`] for the given registered
/// data source and pre-acquired [`SourceReadScope`].
pub fn open_for_scope(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    source: &DataSource,
    scope: &SourceReadScope,
) -> Result<Box<dyn EvidenceReader>, SourceMediaError> {
    scope.validate_full()?;
    let reader = match source.kind {
        DataSourceKind::CephRbd => {
            crate::ceph::build_derived_rbd_runtime(conn, root, case, &source.id)
                .and_then(|runtime| runtime.open_reader())
                .map_err(|error| SourceMediaError::Reader(error.to_string()))?
        }
        DataSourceKind::NestedRange => {
            crate::source_runtime::nested_range::NestedRangeFactory::for_source(
                conn, root, case, &source.id,
            )?
            .open_reader()?
        }
        _ => crate::datasource_service::open_evidence_reader(&source.source_path, &source.kind)?,
    };
    Ok(scope.wrap_for_bounded_read(reader)?)
}
