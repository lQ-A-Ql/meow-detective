//! Generation-based catalog updates for an already verified plaintext reader.

mod build;
mod enumeration;
mod ntfs;
mod publication;
mod result;
mod selection;

use std::{path::Path, sync::atomic::AtomicBool};

use domain::{structure::SourceCaptureRef, DataSource};
use evidence_core::EvidenceReader;
use source_kernel::source_runtime::SourcePublicationLease;

pub use publication::{
    current_bitlocker_catalog, published_bitlocker_catalog, validate_bitlocker_catalog,
};
pub use result::{BitLockerCatalogIdentity, BitLockerCatalogPublication, BitLockerCatalogResult};
pub use selection::BitLockerCatalogSelection;

pub struct BitLockerCatalogRequest<'a> {
    pub connection: &'a rusqlite::Connection,
    pub case_root: &'a Path,
    pub source: &'a DataSource,
    pub identity: &'a BitLockerCatalogIdentity,
    pub plaintext: Box<dyn EvidenceReader>,
    pub input_lease: &'a SourcePublicationLease,
    pub work_key: &'a str,
    pub cancel: &'a AtomicBool,
    pub deadline_unix_ms: Option<u64>,
    pub validate_publication:
        &'a dyn Fn(&rusqlite::Connection) -> Result<(), BitLockerCatalogError>,
}

pub fn build_unlocked_catalog(
    request: BitLockerCatalogRequest<'_>,
) -> Result<BitLockerCatalogResult, BitLockerCatalogError> {
    build::execute(request)
}

#[derive(Debug, thiserror::Error)]
pub enum BitLockerCatalogError {
    #[error("BitLocker catalog input identity differs")]
    Identity,
    #[error("BitLocker catalog generation changed before publication")]
    GenerationChanged,
    #[error("BitLocker catalog publication is missing or inconsistent")]
    Publication,
    #[error("BitLocker catalog partition root is inconsistent")]
    PartitionRoot,
    #[error("BitLocker plaintext filesystem is unsupported")]
    UnsupportedFilesystem,
    #[error("BitLocker plaintext registry authorization is unavailable")]
    DecryptionMaterial,
    #[error("BitLocker catalog activity lost its run owner")]
    LostOwner,
    #[error("BitLocker catalog construction was cancelled")]
    Cancelled,
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),
    #[error(transparent)]
    Generation(#[from] persistence_source::fjall::FjallStorageError),
    #[error(transparent)]
    Encoding(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Enumeration(#[from] crate::parallel_enum::ParallelEnumError),
    #[error(transparent)]
    Staging(#[from] crate::staging::StagingError),
    #[error(transparent)]
    Namespace(#[from] source_kernel::source_runtime::namespace_snapshot::NamespaceSnapshotError),
}

impl From<rusqlite::Error> for BitLockerCatalogError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.into())
    }
}

pub(super) fn active(
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), BitLockerCatalogError> {
    evidence_core::reader::check_read_control(cancel, deadline_unix_ms).map_err(|error| {
        if error.kind() == std::io::ErrorKind::Interrupted {
            BitLockerCatalogError::Cancelled
        } else {
            BitLockerCatalogError::Io(error)
        }
    })
}

pub(super) fn require_capture(
    connection: &rusqlite::Connection,
    capture: &SourceCaptureRef,
) -> Result<(), BitLockerCatalogError> {
    use persistence_sqlite::repositories::{
        datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
    };
    let id = domain::DataSourceId(capture.source.source_id.clone());
    if DataSourceRepo::new(connection).case_id(&id)?.0 != capture.source.case_id {
        return Err(BitLockerCatalogError::Identity);
    }
    let (current, content) = SourceRevisionRepo::new(connection)
        .current(&capture.source.case_id, &capture.source.source_id)?;
    if current != capture.source || content.acquisition_id != capture.acquisition_id {
        return Err(BitLockerCatalogError::Identity);
    }
    Ok(())
}
