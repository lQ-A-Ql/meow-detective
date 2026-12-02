use std::path::Path;

use domain::structure::{SnapshotAnalysisReceipt, SourceRevisionRef, VerificationReceipt};

use super::{source::AnalysisSource, AnalysisResultError, AnalysisResultScope};
use crate::runtime::{ReadWriteSourceStorageHandle, ReadWriteStorageRuntime};

mod read_only;
pub use read_only::ReadOnlySourcePageStorage;

pub struct SourcePageStorage {
    source: AnalysisSource,
    store: ReadWriteSourceStorageHandle,
}

impl SourcePageStorage {
    pub fn open(
        case_root: &Path,
        source: &SourceRevisionRef,
        identity_sha256: &str,
        scope: AnalysisResultScope,
    ) -> Result<Self, AnalysisResultError> {
        Self::open_storage(case_root, source, identity_sha256, scope, true)
    }

    pub fn open_existing(
        case_root: &Path,
        source: &SourceRevisionRef,
        identity_sha256: &str,
        scope: AnalysisResultScope,
    ) -> Result<Self, AnalysisResultError> {
        Self::open_storage(case_root, source, identity_sha256, scope, false)
    }

    fn open_storage(
        case_root: &Path,
        source: &SourceRevisionRef,
        identity_sha256: &str,
        scope: AnalysisResultScope,
        create: bool,
    ) -> Result<Self, AnalysisResultError> {
        let source = AnalysisSource::acquire(case_root, source, scope)?;
        let directory = source.page_directory(identity_sha256, create)?;
        let store = ReadWriteStorageRuntime::open(directory)?.source();
        source.validate()?;
        Ok(Self { source, store })
    }

    pub fn store(&self) -> Result<&ReadWriteSourceStorageHandle, AnalysisResultError> {
        self.source.validate()?;
        Ok(&self.store)
    }

    pub fn validate(&self) -> Result<(), AnalysisResultError> {
        self.source.validate()
    }

    pub fn require_snapshot_inputs(
        &self,
        receipt: &SnapshotAnalysisReceipt,
    ) -> Result<(), AnalysisResultError> {
        self.source.require_receipt_inputs(receipt)
    }

    pub fn require_range_inputs(
        &self,
        receipt: &VerificationReceipt,
    ) -> Result<(), AnalysisResultError> {
        self.source.require_inputs(
            &receipt.source_revision,
            &receipt.dependency_revisions,
            &receipt.generation_identity,
        )
    }
}
