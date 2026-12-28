use std::{
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use domain::{structure::SourceRevisionRef, DataSourceId, DataSourceKind, FileEntry, FileEntryId};
use evidence_core::EvidenceReader;
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::DbError;
use source_kernel::source_runtime::SourceReadScope;
use source_kernel::source_runtime::ValidatedReceipt;
use source_kernel::source_runtime::VerificationBatch;

use super::{
    registered::{
        acquire_registered_scope, verify_registered_access_in_scope, RegisteredAccessRequest,
        BTRFS_FILE_TARGET_PREFIX, CEPHFS_FILE_TARGET_PREFIX,
    },
    TargetAccessError,
};

enum FileSessionBackend {
    Btrfs(fs_btrfs::BtrfsReader, evidence_core::reader::NativeReadLog),
    CephFs,
}

pub struct RegisteredFileSession {
    source: SourceRevisionRef,
    case_root: PathBuf,
    scope: SourceReadScope,
    control: persistence_source::SourceReadSession,
    backend: FileSessionBackend,
    adapter_version: String,
    target_prefix: &'static str,
}

impl RegisteredFileSession {
    pub fn open(
        connection: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        source: SourceRevisionRef,
        cancel: &AtomicBool,
    ) -> Result<Self, RegisteredFileSessionError> {
        super::plan::check_cancel(cancel)?;
        let source_id = DataSourceId(source.source_id.clone());
        let sources = DataSourceRepo::new(connection);
        if sources.case_id(&source_id)?.0 != source.case_id {
            return Err(RegisteredFileSessionError::SourceMismatch);
        }
        let kind = sources.source_kind(&source_id)?;
        let target_prefix = match kind {
            DataSourceKind::BtrfsPool => BTRFS_FILE_TARGET_PREFIX,
            DataSourceKind::CephFs => CEPHFS_FILE_TARGET_PREFIX,
            _ => return Err(RegisteredFileSessionError::UnsupportedSource),
        };
        SourceRevisionRepo::new(connection).require_current(&source)?;
        let version = StorageObjectRepo::new(connection)
            .version_for_source(&source.case_id, &source.source_id)?
            .ok_or(RegisteredFileSessionError::MissingAdapterVersion)?;
        version
            .validate()
            .map_err(|_| RegisteredFileSessionError::RegistrationChanged)?;
        if version.derived_source_id != source.source_id
            || version.adapter_version.trim().is_empty()
        {
            return Err(RegisteredFileSessionError::RegistrationChanged);
        }
        let scope = acquire_registered_scope(connection, case_root, &source)?;
        let control = scope.open_control_reader()?;
        if persistence_source::control::source_id(&control)?.as_deref()
            != Some(source.source_id.as_str())
        {
            return Err(RegisteredFileSessionError::SourceMismatch);
        }
        let backend = match kind {
            DataSourceKind::BtrfsPool => {
                let (filesystem, observations) = crate::btrfs_pool::open_observed_filesystem(
                    connection, &source, &scope, cancel,
                )
                .map_err(|error| TargetAccessError::Io(std::io::Error::other(error)))?;
                FileSessionBackend::Btrfs(filesystem, observations)
            }
            DataSourceKind::CephFs => FileSessionBackend::CephFs,
            _ => unreachable!(),
        };
        scope.validate_full()?;
        super::plan::check_cancel(cancel)?;
        Ok(Self {
            source,
            case_root: case_root.canonicalize()?,
            scope,
            control,
            backend,
            adapter_version: version.adapter_version,
            target_prefix,
        })
    }

    pub fn target_prefix(&self) -> &'static str {
        self.target_prefix
    }

    pub fn file_entry(&self, id: &FileEntryId) -> Result<FileEntry, RegisteredFileSessionError> {
        self.scope.validate_cached()?;
        let entry = FileRepo::new(&self.control)
            .find_by_id(id)?
            .ok_or(RegisteredFileSessionError::MissingFile)?;
        if entry.data_source_id.0 != self.source.source_id {
            return Err(RegisteredFileSessionError::SourceMismatch);
        }
        if !entry.is_file() {
            return Err(RegisteredFileSessionError::NotFile);
        }
        self.scope.validate_cached()?;
        Ok(entry)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn verify(
        &self,
        connection: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        request: RegisteredAccessRequest,
        batch: &VerificationBatch,
        expected_sha256: Option<&str>,
        fresh: bool,
        cancel: &AtomicBool,
    ) -> Result<Arc<ValidatedReceipt>, RegisteredFileSessionError> {
        self.verify_checked(
            connection,
            case_root,
            request,
            batch,
            expected_sha256,
            fresh,
            cancel,
            None,
        )
    }

    pub fn verify_catalog_entry(
        &self,
        connection: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        request: RegisteredAccessRequest,
        batch: &VerificationBatch,
        entry: &FileEntry,
        cancel: &AtomicBool,
    ) -> Result<Arc<ValidatedReceipt>, RegisteredFileSessionError> {
        self.verify_checked(
            connection,
            case_root,
            request,
            batch,
            None,
            false,
            cancel,
            Some(entry),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_checked(
        &self,
        connection: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        request: RegisteredAccessRequest,
        batch: &VerificationBatch,
        expected_sha256: Option<&str>,
        fresh: bool,
        cancel: &AtomicBool,
        catalog_entry: Option<&FileEntry>,
    ) -> Result<Arc<ValidatedReceipt>, RegisteredFileSessionError> {
        source_kernel::source_runtime::check_active(cancel, request.demand.deadline_unix_ms)?;
        if request.demand.source_revision != self.source {
            return Err(RegisteredFileSessionError::SourceMismatch);
        }
        if case_root.canonicalize()? != self.case_root {
            return Err(RegisteredFileSessionError::ContextMismatch);
        }
        let file_id = request
            .file_id
            .as_ref()
            .ok_or(RegisteredFileSessionError::MissingFile)?;
        let entry = self.file_entry(file_id)?;
        if entry.size != Some(request.demand.ranges.target_size())
            || catalog_entry.is_some_and(|expected| {
                expected.id != entry.id
                    || expected.data_source_id != entry.data_source_id
                    || expected.path != entry.path
                    || expected.size != entry.size
                    || expected.hash_sha256 != entry.hash_sha256
                    || expected.encrypted != entry.encrypted
                    || expected.parent_id != entry.parent_id
                    || expected.modified_at != entry.modified_at
                    || expected.changed_at != entry.changed_at
            })
        {
            return Err(RegisteredFileSessionError::EntryChanged);
        }
        if entry.size == Some(0) {
            return Err(RegisteredFileSessionError::EmptyFile);
        }
        if entry.encrypted {
            return Err(RegisteredFileSessionError::EncryptedFile);
        }
        let expected = if request.demand.ranges.is_full() {
            entry.hash_sha256.as_deref().or(expected_sha256)
        } else {
            expected_sha256
        };
        if request.demand.ranges.is_full()
            && entry.hash_sha256.is_some()
            && expected_sha256.is_some()
            && expected_sha256 != entry.hash_sha256.as_deref()
        {
            return Err(RegisteredFileSessionError::EntryChanged);
        }
        let selected = if matches!(self.backend, FileSessionBackend::Btrfs(..)) {
            let ranges = request.demand.ranges.ranges();
            let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else {
                return Err(TargetAccessError::Io(std::io::Error::other(
                    "empty byte range selection",
                ))
                .into());
            };
            let length = last.end().checked_sub(first.start()).ok_or_else(|| {
                TargetAccessError::Io(std::io::Error::other("invalid byte range span"))
            })?;
            let range = domain::structure::ByteRange::new(first.start(), length)
                .map_err(std::io::Error::other)?;
            Some(
                super::read_operations::selected::observed(
                    connection,
                    self.scope.clone(),
                    &self.source,
                    range,
                    &request.demand.target_fingerprint,
                )
                .map_err(|error| TargetAccessError::Io(std::io::Error::other(error)))?
                .plan,
            )
        } else {
            None
        };
        Ok(verify_registered_access_in_scope(
            connection,
            &self.case_root,
            &request,
            self.scope.clone(),
            selected.as_deref(),
            batch,
            &self.adapter_version,
            expected,
            fresh,
            cancel,
            || self.open_file(connection, &entry, selected.clone()),
        )?)
    }

    fn open_file(
        &self,
        connection: &(impl CaseReadAccess + ?Sized),
        entry: &FileEntry,
        selected: Option<Arc<domain::structure::ReadOperationPlan>>,
    ) -> Result<Box<dyn EvidenceReader>, TargetAccessError> {
        self.scope.validate_full()?;
        let reader = match &self.backend {
            FileSessionBackend::Btrfs(filesystem, observations) => {
                let path = entry.path.strip_prefix("[P0]/").unwrap_or(&entry.path);
                let reader = crate::btrfs_pool::open_file_in_filesystem(
                    filesystem,
                    path,
                    entry.size.ok_or(TargetAccessError::UnsupportedTarget)?,
                )?;
                Box::new(source_kernel::source_runtime::NativeProofReader::new(
                    reader,
                    self.scope.clone(),
                    selected.ok_or(TargetAccessError::UnsupportedTarget)?,
                    observations.clone(),
                )?) as Box<dyn EvidenceReader>
            }
            FileSessionBackend::CephFs => {
                crate::file_service::cephfs_adapter::open_evidence_file_with_control(
                    connection,
                    &self.case_root,
                    &self.source,
                    &self.control,
                    &entry.id,
                )
                .map_err(|error| TargetAccessError::Io(std::io::Error::other(error)))?
            }
        };
        self.scope.validate_full()?;
        Ok(reader)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RegisteredFileSessionError {
    #[error("registered file session supports only Btrfs pools and CephFS sources")]
    UnsupportedSource,
    #[error("registered file session source or file owner differs")]
    SourceMismatch,
    #[error("registered file session belongs to another case workspace")]
    ContextMismatch,
    #[error("registered file source has no native adapter version")]
    MissingAdapterVersion,
    #[error("registered file source version is invalid")]
    RegistrationChanged,
    #[error("registered file is absent from the source catalog")]
    MissingFile,
    #[error("registered file target is not a file")]
    NotFile,
    #[error("registered file metadata differs from the read request")]
    EntryChanged,
    #[error("empty files do not require content verification")]
    EmptyFile,
    #[error("registered file requires decryption")]
    EncryptedFile,
    #[error(transparent)]
    Access(#[from] TargetAccessError),
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
