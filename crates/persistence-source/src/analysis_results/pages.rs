use std::path::Path;

use domain::structure::{SnapshotAnalysisReceipt, SourceRevisionRef, VerificationReceipt};

use super::{
    source::AnalysisSource, storage, AnalysisResult, AnalysisResultError, AnalysisResultRef,
    AnalysisResultScope,
};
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
        Self::from_source(source)
    }

    pub(super) fn from_source(source: AnalysisSource) -> Result<Self, AnalysisResultError> {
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

    pub fn write_result(
        &self,
        receipt: &SnapshotAnalysisReceipt,
        output: &serde_json::Value,
    ) -> Result<AnalysisResultRef, AnalysisResultError> {
        super::validate_write(receipt, output)?;
        self.source.require_receipt_inputs(receipt)?;
        self.write_validated_result(receipt, output)
    }

    pub(super) fn write_validated_result(
        &self,
        receipt: &SnapshotAnalysisReceipt,
        output: &serde_json::Value,
    ) -> Result<AnalysisResultRef, AnalysisResultError> {
        let reference = storage::write(self.store.source_store(), receipt, output)?;
        self.source.require_receipt_inputs(receipt)?;
        Ok(reference)
    }

    pub fn read_result(&self, receipt_id: &str) -> Result<AnalysisResult, AnalysisResultError> {
        super::validate_receipt_id(receipt_id)?;
        self.source.validate(true)?;
        let result = storage::read(
            self.store.source_store(),
            self.source.revision(),
            receipt_id,
        )?;
        self.source.require_read_receipt(&result.receipt)?;
        Ok(result)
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
