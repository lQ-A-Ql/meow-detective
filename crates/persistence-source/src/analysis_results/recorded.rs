use std::path::Path;

use domain::structure::SourceRevisionRef;

use super::{
    read_work, source::AnalysisSource, storage, validate_receipt_id, AnalysisResult,
    AnalysisResultError, AnalysisResultScope,
};
use crate::runtime::{ReadOnlySourceStorageHandle, ReadOnlyStorageRuntime};

/// Reads immutable output for a recorded revision, including retained generations.
/// Only the connections are reused. Each read verifies its own manifest and receipt.
pub struct RecordedResultReader {
    source: AnalysisSource,
    store: ReadOnlySourceStorageHandle,
    store_id: String,
}

impl RecordedResultReader {
    pub fn open(
        case_root: &Path,
        revision: &SourceRevisionRef,
        receipt_id: &str,
        scope: AnalysisResultScope,
    ) -> Result<Self, AnalysisResultError> {
        let store_id = validate_receipt_id(receipt_id)?;
        let source = AnalysisSource::acquire(case_root, revision, scope, false)?;
        let directory = source.read_page_directory(store_id)?;
        let store = ReadOnlyStorageRuntime::open(directory)?.source();
        read_work::record_open();
        Ok(Self {
            source,
            store,
            store_id: store_id.to_owned(),
        })
    }

    pub fn read(&self, receipt_id: &str) -> Result<AnalysisResult, AnalysisResultError> {
        if validate_receipt_id(receipt_id)? != self.store_id {
            return Err(AnalysisResultError::AttemptMismatch);
        }
        self.source.read_page_directory(&self.store_id)?;
        let result = storage::read(
            self.store.source_store(),
            self.source.revision(),
            receipt_id,
        )?;
        self.source.require_read_receipt(&result.receipt)?;
        Ok(result)
    }
}
