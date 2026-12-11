use persistence_source::{fjall::KeyspaceName, repositories::artifact_repo::ArtifactRepo};
use rusqlite::Connection;

use crate::analysis_service::AnalysisServiceError;

pub trait AnalysisQuerySource {
    fn connection(&self) -> &Connection;
    fn artifacts(&self) -> ArtifactRepo<'_>;
    fn read_summary_cache(&self, key: &[u8]) -> Result<Option<Vec<u8>>, AnalysisServiceError>;
}

impl AnalysisQuerySource for Connection {
    fn connection(&self) -> &Connection {
        self
    }

    fn artifacts(&self) -> ArtifactRepo<'_> {
        ArtifactRepo::new(self)
    }

    fn read_summary_cache(&self, key: &[u8]) -> Result<Option<Vec<u8>>, AnalysisServiceError> {
        let store = persistence_source::runtime::require_source_store(self)?;
        let snapshot = store.database().read_snapshot();
        store
            .read_raw(&snapshot, KeyspaceName::Meta, key)
            .map_err(|error| AnalysisServiceError::Other(error.to_string()))
    }
}
