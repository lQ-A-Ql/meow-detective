//! Source-local catalog projection helpers shared by enumeration and import.
//!
//! The import pipeline and the file-service enumeration path both mirror the
//! catalog records of a source database into the active source store. The
//! helpers live here so the evidence layer never has to reach up into the
//! import pipeline.

use evidence_core::reader::check_read_control;
use persistence_source::runtime::ReadWriteSourceStorageHandle;
use persistence_source::store::{PersistMode, ScanDirection, SourceReadHandle};
use persistence_source::SourceReadAccess;
use std::sync::atomic::AtomicBool;

#[derive(Debug, thiserror::Error)]
pub enum CatalogProjectionError {
    #[error("source generation owner differs from the catalog projection source")]
    SourceOwnerMismatch,
    #[error("catalog projection source generation is missing")]
    GenerationMissing,
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),
    #[error(transparent)]
    Fjall(#[from] persistence_source::store::StorageError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl domain::error::ServiceErrorCategory for CatalogProjectionError {
    fn category(&self) -> domain::error::ErrorCategory {
        use domain::error::{ErrorCategory, ServiceErrorCategory};
        if let Some(resource) = source_kernel::resource_budget::ResourceError::find(self) {
            return resource.category();
        }
        match self {
            Self::SourceOwnerMismatch | Self::GenerationMissing => ErrorCategory::Validation,
            Self::Database(error) => ServiceErrorCategory::category(error),
            Self::Storage(error) => storage_category(error),
            Self::Fjall(error) => fjall_category(error),
            Self::Io(error) => match error.kind() {
                std::io::ErrorKind::Interrupted => ErrorCategory::Cancelled,
                std::io::ErrorKind::TimedOut => ErrorCategory::Timeout,
                _ => ErrorCategory::Io,
            },
        }
    }
}

fn storage_category(
    error: &persistence_source::runtime::StorageRuntimeError,
) -> domain::error::ErrorCategory {
    use domain::error::{ErrorCategory, ServiceErrorCategory};
    use persistence_source::runtime::StorageRuntimeError;
    match error {
        StorageRuntimeError::Control(error) => ServiceErrorCategory::category(error),
        StorageRuntimeError::Source(error) => fjall_category(error),
        StorageRuntimeError::SourceClosing(_) => ErrorCategory::Cancelled,
        StorageRuntimeError::InvalidSourceId(_)
        | StorageRuntimeError::InvalidRoot(_)
        | StorageRuntimeError::MissingRoot(_)
        | StorageRuntimeError::MissingArtifactDirectory(_)
        | StorageRuntimeError::SourceNotReady(_)
        | StorageRuntimeError::TimelineProjectionNotReady { .. } => ErrorCategory::Validation,
        StorageRuntimeError::Artifacts(_) | StorageRuntimeError::RegistryPoisoned => {
            ErrorCategory::Internal
        }
    }
}

fn fjall_category(error: &persistence_source::store::StorageError) -> domain::error::ErrorCategory {
    use domain::error::ErrorCategory;
    match error {
        persistence_source::store::StorageError::Cancelled => ErrorCategory::Cancelled,
        persistence_source::store::StorageError::Io(_)
        | persistence_source::store::StorageError::StorageLocked { .. } => ErrorCategory::Io,
        _ => ErrorCategory::Internal,
    }
}

const PAGE_SIZE: usize = 512;

fn origin(
    connection: &(impl SourceReadAccess + ?Sized),
    source_id: &str,
) -> Result<SourceReadHandle, CatalogProjectionError> {
    let owner = persistence_source::control::identity::source_id(connection)?;
    if owner.as_deref() != Some(source_id) {
        return Err(CatalogProjectionError::SourceOwnerMismatch);
    }
    persistence_source::runtime::open_store(connection)?
        .ok_or(CatalogProjectionError::GenerationMissing)
}

/// Mirrors the source catalog into the active source store of `source`.
pub fn mirror_catalog_records_from_connection(
    connection: &(impl SourceReadAccess + ?Sized),
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<(), CatalogProjectionError> {
    mirror_catalog_records_from_connection_with_control(
        connection,
        source,
        source_id,
        &AtomicBool::new(false),
        None,
    )
}

pub fn mirror_catalog_records_from_connection_with_control(
    connection: &(impl SourceReadAccess + ?Sized),
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), CatalogProjectionError> {
    check_control(cancel, deadline_unix_ms)?;
    let store = origin(connection, source_id)?;
    if store.path() == source.source_store().database().path() {
        return check_control(cancel, deadline_unix_ms);
    }
    let records = persistence_source::runtime::ReadOnlyStorageRuntime::open(store.path())?.source();
    let snapshot = records.snapshot();
    let mut cursor = None;
    loop {
        check_control(cancel, deadline_unix_ms)?;
        let page = records.catalog_list_all(
            &snapshot,
            source_id,
            cursor.as_deref(),
            ScanDirection::Forward,
            PAGE_SIZE,
        )?;
        check_control(cancel, deadline_unix_ms)?;
        source.catalog_upsert_batch(&page.records, PersistMode::Buffer)?;
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    check_control(cancel, deadline_unix_ms)
}

fn check_control(
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), CatalogProjectionError> {
    Ok(check_read_control(cancel, deadline_unix_ms)?)
}

/// Marks the catalog projection of `source` as seeded for `source_id`.
pub fn mark_catalog_projection_seeded(
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<(), CatalogProjectionError> {
    persistence_source::store::meta::mark_catalog_projection_seeded(source, source_id)?;
    Ok(())
}
