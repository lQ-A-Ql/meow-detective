use std::path::Path;

use domain::structure::{SourceRevisionRef, StructureAttemptRef, VerificationReceipt};

use crate::analysis_results::{
    source::AnalysisSource, storage, AnalysisResult, AnalysisResultError, AnalysisResultScope,
};
use crate::runtime::{ReadOnlySourceStorageHandle, ReadOnlyStorageRuntime};

impl super::SourcePageStorage {
    pub fn into_read_only(self) -> Result<ReadOnlySourcePageStorage, AnalysisResultError> {
        self.source.validate(true)?;
        Ok(ReadOnlySourcePageStorage {
            source: self.source,
            store: self.store.into_read_only(),
            store_id: self.store_id,
        })
    }
}

pub struct ReadOnlySourcePageStorage {
    source: AnalysisSource,
    store: ReadOnlySourceStorageHandle,
    store_id: String,
}

impl ReadOnlySourcePageStorage {
    pub fn open(
        case_root: &Path,
        source: &SourceRevisionRef,
        scope: AnalysisResultScope,
        attempt: &StructureAttemptRef,
    ) -> Result<Self, AnalysisResultError> {
        let source = AnalysisSource::acquire(case_root, source, scope, true)?;
        let store_id = attempt.publication_store_id()?;
        let directory = source.read_page_directory(&store_id)?;
        let store = ReadOnlyStorageRuntime::open(directory)?.source();
        source.validate(true)?;
        Ok(Self {
            source,
            store,
            store_id,
        })
    }

    pub fn store(&self) -> Result<&ReadOnlySourceStorageHandle, AnalysisResultError> {
        self.source.validate(true)?;
        Ok(&self.store)
    }

    pub fn read_result(&self, receipt_id: &str) -> Result<AnalysisResult, AnalysisResultError> {
        super::require_receipt_store(&self.store_id, receipt_id)?;
        self.source.validate(true)?;
        let result = storage::read(
            self.store.source_store(),
            self.source.revision(),
            receipt_id,
        )?;
        self.source.require_read_receipt(&result.receipt)?;
        Ok(result)
    }

    pub fn require_range_inputs(
        &self,
        receipt: &VerificationReceipt,
    ) -> Result<(), AnalysisResultError> {
        super::require_attempt(&self.store_id, &receipt.attempt)?;
        self.source.require_inputs(
            &receipt.source_revision,
            &receipt.dependency_revisions,
            &receipt.generation_identity,
        )
    }
}
