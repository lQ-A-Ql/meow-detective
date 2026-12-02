use std::path::Path;

use domain::structure::{SourceRevisionRef, VerificationReceipt};

use crate::analysis_results::{source::AnalysisSource, AnalysisResultError, AnalysisResultScope};
use crate::runtime::{ReadOnlySourceStorageHandle, ReadOnlyStorageRuntime};

pub struct ReadOnlySourcePageStorage {
    source: AnalysisSource,
    store: ReadOnlySourceStorageHandle,
}

impl ReadOnlySourcePageStorage {
    pub fn open(
        case_root: &Path,
        source: &SourceRevisionRef,
        identity_sha256: &str,
        scope: AnalysisResultScope,
    ) -> Result<Self, AnalysisResultError> {
        let source = AnalysisSource::acquire(case_root, source, scope)?;
        let directory = source.page_directory(identity_sha256, false)?;
        let store = ReadOnlyStorageRuntime::open(directory)?.source();
        source.validate()?;
        Ok(Self { source, store })
    }

    pub fn store(&self) -> Result<&ReadOnlySourceStorageHandle, AnalysisResultError> {
        self.source.validate()?;
        Ok(&self.store)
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
