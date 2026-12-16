use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{
    structure::{
        ByteRange, ByteRangeSet, ByteRangeSetError, ReadDemand, ReadDemandError, ReadIntent,
        ReadVerification, SourceRevisionRef, StructureAttemptRef, StructureRequestError,
        StructureResourcePolicy,
    },
    DataSourceId, DataSourceKind, FileEntry,
};
use evidence_access::structure_access::{
    RegisteredAccessRequest, RegisteredFileSession, RegisteredFileSessionError,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::DbError;
use source_kernel::source_runtime::ValidatedReceipt;
use source_kernel::source_runtime::VerificationBatch;

pub struct NamespaceFileVerifier {
    source: SourceRevisionRef,
    session: RegisteredFileSession,
    batch: VerificationBatch,
    attempt: StructureAttemptRef,
}

impl NamespaceFileVerifier {
    /// Each namespace page owns a new verifier and its bounded receipt batch.
    pub fn new(
        connection: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        source: SourceRevisionRef,
        attempt: StructureAttemptRef,
        policy: &StructureResourcePolicy,
        cancel: &AtomicBool,
    ) -> Result<Self, NamespaceFileVerificationError> {
        if source.case_id.trim().is_empty()
            || source.source_id.trim().is_empty()
            || source.revision == 0
            || attempt.attempt_id.trim().is_empty()
            || attempt.owner.trim().is_empty()
        {
            return Err(NamespaceFileVerificationError::InvalidIdentity);
        }
        let kind =
            DataSourceRepo::new(connection).source_kind(&DataSourceId(source.source_id.clone()))?;
        if !matches!(kind, DataSourceKind::BtrfsPool | DataSourceKind::CephFs) {
            return Err(NamespaceFileVerificationError::UnsupportedSource);
        }
        let session = RegisteredFileSession::open(connection, case_root, source.clone(), cancel)?;
        Ok(Self {
            source,
            session,
            batch: VerificationBatch::new(Some(attempt.clone()))?.with_native_trace(Arc::new(
                super::native_read_trace::NativeTraceFactory::new(case_root, policy)?,
            ))?,
            attempt,
        })
    }

    pub fn verify(
        &self,
        connection: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        entry: &FileEntry,
        ranges: Option<Vec<ByteRange>>,
        policy: &StructureResourcePolicy,
        cancel: &AtomicBool,
    ) -> Result<Arc<ValidatedReceipt>, NamespaceFileVerificationError> {
        validate_entry_owner(&self.source, entry)?;
        policy.validate()?;
        source_kernel::source_runtime::check_active(cancel, policy.deadline_unix_ms)?;
        let current = self.registered_entry(entry)?;
        let size = current
            .size
            .ok_or(NamespaceFileVerificationError::MissingSize)?;
        if size == 0 {
            return Err(NamespaceFileVerificationError::EmptyFile);
        }
        if current.encrypted {
            return Err(NamespaceFileVerificationError::EncryptedFile);
        }
        let ranges = match ranges {
            Some(ranges) => ByteRangeSet::new(size, ranges)?,
            None => ByteRangeSet::full(size)?,
        };
        let expected = ranges
            .is_full()
            .then_some(current.hash_sha256.as_deref())
            .flatten();
        let fingerprint = format!("{}{}", self.session.target_prefix(), current.id.0);
        let demand = ReadDemand::new(
            self.source.clone(),
            fingerprint.clone(),
            ReadIntent::ContentRead,
            ranges,
            policy.priority,
            policy.deadline_unix_ms,
            true,
            vec![fingerprint],
            ReadVerification::ContentDigest,
        )?
        .with_attempt(self.attempt.clone())?;
        Ok(self.session.verify(
            connection,
            case_root,
            RegisteredAccessRequest {
                demand,
                file_id: Some(current.id),
            },
            &self.batch,
            expected,
            false,
            cancel,
        )?)
    }

    fn registered_entry(
        &self,
        entry: &FileEntry,
    ) -> Result<FileEntry, NamespaceFileVerificationError> {
        let current = self.session.file_entry(&entry.id)?;
        validate_entry_owner(&self.source, &current)?;
        if current.path != entry.path
            || current.size != entry.size
            || current.hash_sha256 != entry.hash_sha256
            || current.encrypted != entry.encrypted
            || current.parent_id != entry.parent_id
            || current.modified_at != entry.modified_at
            || current.changed_at != entry.changed_at
        {
            return Err(NamespaceFileVerificationError::EntryChanged);
        }
        Ok(current)
    }
}

fn validate_entry_owner(
    source: &SourceRevisionRef,
    entry: &FileEntry,
) -> Result<(), NamespaceFileVerificationError> {
    if entry.data_source_id.0 != source.source_id {
        return Err(NamespaceFileVerificationError::EntryOwnerMismatch);
    }
    if !entry.is_file() {
        return Err(NamespaceFileVerificationError::NotFile);
    }
    if entry.id.0.trim().is_empty() {
        return Err(NamespaceFileVerificationError::InvalidIdentity);
    }
    Ok(())
}

#[derive(Debug, thiserror::Error)]
pub enum NamespaceFileVerificationError {
    #[error("namespace file verification identity is invalid")]
    InvalidIdentity,
    #[error("namespace file verification supports only Btrfs pools and CephFS sources")]
    UnsupportedSource,
    #[error("namespace file belongs to another source")]
    EntryOwnerMismatch,
    #[error("namespace target is not a file")]
    NotFile,
    #[error("namespace file record changed")]
    EntryChanged,
    #[error("namespace file has no recorded size")]
    MissingSize,
    #[error("empty namespace files do not require content verification")]
    EmptyFile,
    #[error("namespace file requires decryption")]
    EncryptedFile,
    #[error(transparent)]
    Policy(#[from] StructureRequestError),
    #[error(transparent)]
    Ranges(#[from] ByteRangeSetError),
    #[error(transparent)]
    Demand(#[from] ReadDemandError),
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Session(#[from] RegisteredFileSessionError),
    #[error(transparent)]
    Trace(#[from] super::native_read_trace::NativeTraceError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
