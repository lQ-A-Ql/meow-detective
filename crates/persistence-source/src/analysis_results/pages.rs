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
        scope: AnalysisResultScope,
    ) -> Result<Self, AnalysisResultError> {
        let source = AnalysisSource::acquire(case_root, source, scope, true)?;
        let directory = source.write_page_directory()?;
        let store = ReadWriteStorageRuntime::open(directory)?.source();
        source.validate(true)?;
        Ok(Self { source, store })
    }

    pub fn store(&self) -> Result<&ReadWriteSourceStorageHandle, AnalysisResultError> {
        self.source.validate(true)?;
        Ok(&self.store)
    }

    /// Returns the storage handle after a successful batch-boundary validation.
    /// Callers processing a bounded batch must validate again when the batch ends.
    pub fn validated_store(&self) -> &ReadWriteSourceStorageHandle {
        &self.store
    }

    pub fn validate(&self) -> Result<(), AnalysisResultError> {
        self.source.validate(true)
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
