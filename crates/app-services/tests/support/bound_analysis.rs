use persistence_source::SourceWriteSession;
use persistence_sqlite::CaseWriteSession;
use std::path::Path;

use analysis_core::analysis_service::{AnalysisInput, AnalysisServiceError};
use domain::{structure::SourceCaptureRef, CaseId, DataSourceId, DataSourcePlatform};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use source_kernel::source_runtime::SourcePublicationLease;
use source_kernel::source_runtime::SourceReadScope;

pub struct PreparedAnalysis<'case> {
    pub(super) case: &'case mut CaseWriteSession,
    pub(super) root: &'case Path,
    source: SourceWriteSession,
    pub(super) scope: SourceReadScope,
    publication: SourcePublicationLease,
    platform: DataSourcePlatform,
}

impl<'case> PreparedAnalysis<'case> {
    pub fn new(
        connection: &'case mut CaseWriteSession,
        root: &'case Path,
        case: &CaseId,
        source: &DataSourceId,
    ) -> Result<Self, AnalysisServiceError> {
        let sources = DataSourceRepo::new(&*connection);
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
            SourceRevisionRepo::new(&*connection).current(&case.0, &source.0)?;
        let capture = SourceCaptureRef::new(revision, content.acquisition_id)
            .map_err(|error| AnalysisServiceError::InvalidInput(error.to_string()))?;
        let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
            connection,
            root,
            &capture.source,
        )?;
        let publication = SourcePublicationLease::acquire_verified_scope(scope.clone())?;
        let source = SourceWriteSession::open_registered(&*connection, root, source)?;
        Ok(Self {
            case: connection,
            root,
            source,
            scope,
            publication,
            platform,
        })
    }

    pub fn input(&mut self) -> Result<AnalysisInput<'_>, AnalysisServiceError> {
        AnalysisInput::new(
            &mut *self.case,
            &mut self.source,
            self.root,
            self.scope.clone(),
            self.publication.clone(),
            self.platform,
        )
    }
}
