use std::path::Path;

use analysis_core::analysis_service::{AnalysisBaseline, AnalysisInput, AnalysisServiceError};
use domain::{structure::SourceCaptureRef, CaseId, DataSourceId, DataSourcePlatform};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use source_kernel::source_runtime::{read_scope::SourceReadScope, SourcePublicationLease};

pub struct PreparedAnalysis<'case> {
    case: &'case rusqlite::Connection,
    root: &'case Path,
    source: rusqlite::Connection,
    scope: SourceReadScope,
    publication: SourcePublicationLease,
    platform: DataSourcePlatform,
    pub capture: SourceCaptureRef,
}

impl<'case> PreparedAnalysis<'case> {
    pub fn new(
        connection: &'case rusqlite::Connection,
        root: &'case Path,
        case: &CaseId,
        source: &DataSourceId,
    ) -> Result<Self, AnalysisServiceError> {
        let sources = DataSourceRepo::new(connection);
        if sources.case_id(source)? != *case {
            return Err(AnalysisServiceError::InvalidInput(
                "test analysis source belongs to another case".into(),
            ));
        }
        let storage = sources
            .find_storage(source)?
            .ok_or_else(|| AnalysisServiceError::NotFound("Data source", source.0.clone()))?;
        let platform = DataSourcePlatform::parse_explicit(&storage.platform)
            .map_err(|error| AnalysisServiceError::InvalidInput(error.to_string()))?;
        let (revision, content) =
            SourceRevisionRepo::new(connection).current(&case.0, &source.0)?;
        let capture = SourceCaptureRef::new(revision, content.acquisition_id)
            .map_err(|error| AnalysisServiceError::InvalidInput(error.to_string()))?;
        let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
            connection,
            root,
            &capture.source,
        )?;
        let publication = SourcePublicationLease::acquire_verified_scope(scope.clone())?;
        let source =
            persistence_source::control::open_registered_source_db(connection, root, source)?;
        Ok(Self {
            case: connection,
            root,
            source,
            scope,
            publication,
            platform,
            capture,
        })
    }

    pub fn input(&self) -> Result<AnalysisInput<'_>, AnalysisServiceError> {
        AnalysisInput::new(
            self.case,
            &self.source,
            self.root,
            self.scope.clone(),
            self.publication.clone(),
            self.platform,
        )
    }

    pub fn baseline(&self) -> Result<AnalysisBaseline, AnalysisServiceError> {
        AnalysisBaseline::resolve(
            self.case,
            self.root,
            &self.scope,
            &std::sync::atomic::AtomicBool::new(false),
        )
    }
}
