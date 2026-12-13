use std::path::Path;

use domain::structure::{SourceRevisionRef, VerificationReceipt};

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
        })
    }
}

pub struct ReadOnlySourcePageStorage {
    source: AnalysisSource,
    store: ReadOnlySourceStorageHandle,
}

impl ReadOnlySourcePageStorage {
    pub fn open(
        case_root: &Path,
        source: &SourceRevisionRef,
        scope: AnalysisResultScope,
    ) -> Result<Self, AnalysisResultError> {
        let source = AnalysisSource::acquire(case_root, source, scope, true)?;
        let directory = source.read_page_directory()?;
        let store = ReadOnlyStorageRuntime::open(directory)?.source();
        source.validate(true)?;
        Ok(Self { source, store })
    }

    pub fn store(&self) -> Result<&ReadOnlySourceStorageHandle, AnalysisResultError> {
        self.source.validate(true)?;
        Ok(&self.store)
    }

    pub fn read_result(&self, receipt_id: &str) -> Result<AnalysisResult, AnalysisResultError> {
        super::super::validate_receipt_id(receipt_id)?;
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
        self.source.require_inputs(
            &receipt.source_revision,
            &receipt.dependency_revisions,
            &receipt.generation_identity,
        )
    }
}
