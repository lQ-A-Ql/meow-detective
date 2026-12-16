use persistence_source::repositories::ArtifactRepo;
use persistence_source::store as meta;
use persistence_source::SourceReadAccess;
use persistence_source::SourceReadView;

use crate::analysis_service::AnalysisServiceError;

pub trait AnalysisQuerySource {
    fn connection(&self) -> SourceReadView<'_>;
    fn artifacts(&self) -> ArtifactRepo<'_>;
    fn read_summary_cache(&self, key: &[u8]) -> Result<Option<Vec<u8>>, AnalysisServiceError>;
    fn result(&self) -> Option<domain::evidence_lineage::ReceiptRef>;
    fn record_identity(
        &self,
        artifact: &str,
    ) -> Result<Option<domain::analysis_query::AnalysisRecordIdentityDto>, AnalysisServiceError>;
}

impl<T: SourceReadAccess> AnalysisQuerySource for T {
    fn result(&self) -> Option<domain::evidence_lineage::ReceiptRef> {
        None
    }

    fn record_identity(
        &self,
        _artifact: &str,
    ) -> Result<Option<domain::analysis_query::AnalysisRecordIdentityDto>, AnalysisServiceError>
    {
        Ok(None)
    }

    fn connection(&self) -> SourceReadView<'_> {
        self.read()
    }

    fn artifacts(&self) -> ArtifactRepo<'_> {
        ArtifactRepo::read_only(self)
    }

    fn read_summary_cache(&self, key: &[u8]) -> Result<Option<Vec<u8>>, AnalysisServiceError> {
        let store = persistence_source::runtime::require_source_store(self)?;
        let snapshot = store.read_snapshot();
        meta::read_summary_cache_raw(&store, &snapshot, key)
            .map_err(|error| AnalysisServiceError::Other(error.to_string()))
    }
}
