use std::path::Path;

use domain::structure::{
    SnapshotAnalysisReceipt, SourceRevisionRef, StructureAttemptRef, VerificationReceipt,
};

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
    store_id: String,
}

impl SourcePageStorage {
    pub fn open(
        case_root: &Path,
        source: &SourceRevisionRef,
        scope: AnalysisResultScope,
        attempt: &StructureAttemptRef,
    ) -> Result<Self, AnalysisResultError> {
        let source = AnalysisSource::acquire(case_root, source, scope, true)?;
        Self::from_source(source, attempt)
    }

    pub(super) fn from_source(
        source: AnalysisSource,
        attempt: &StructureAttemptRef,
    ) -> Result<Self, AnalysisResultError> {
        let store_id = attempt.publication_store_id()?;
        let directory = source.write_page_directory(&store_id)?;
        let store = ReadWriteStorageRuntime::open(directory)?.source();
        source.validate(true)?;
        Ok(Self {
            source,
            store,
            store_id,
        })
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
        require_attempt(&self.store_id, &receipt.attempt)?;
        let reference = storage::write(self.store.source_store(), receipt, output)?;
        self.source.require_receipt_inputs(receipt)?;
        Ok(reference)
    }

    pub fn read_result(&self, receipt_id: &str) -> Result<AnalysisResult, AnalysisResultError> {
        require_receipt_store(&self.store_id, receipt_id)?;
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
        require_attempt(&self.store_id, &receipt.attempt)?;
        self.source.require_receipt_inputs(receipt)
    }

    pub fn require_range_inputs(
        &self,
        receipt: &VerificationReceipt,
    ) -> Result<(), AnalysisResultError> {
        require_attempt(&self.store_id, &receipt.attempt)?;
        self.source.require_inputs(
            &receipt.source_revision,
            &receipt.dependency_revisions,
            &receipt.generation_identity,
        )
    }
}

fn require_attempt(store: &str, attempt: &StructureAttemptRef) -> Result<(), AnalysisResultError> {
    if store != attempt.publication_store_id()? {
        return Err(AnalysisResultError::AttemptMismatch);
    }
    Ok(())
}

fn require_receipt_store(store: &str, receipt_id: &str) -> Result<(), AnalysisResultError> {
    if store != super::validate_receipt_id(receipt_id)? {
        return Err(AnalysisResultError::AttemptMismatch);
    }
    Ok(())
}
