use std::path::Path;

use domain::{CaseId, DataSourceId, DataSourceKind, DataSourcePlatform};
use persistence_source::{SourceReadAccess, SourceWriteSession};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};
use source_kernel::source_runtime::SourcePublicationLease;
use source_kernel::source_runtime::SourceReadScope;

use super::AnalysisServiceError;

pub struct AnalysisInput<'case> {
    case_connection: &'case mut CaseWriteSession,
    source_connection: &'case mut SourceWriteSession,
    case_root: &'case Path,
    case_id: CaseId,
    source_id: DataSourceId,
    scope: SourceReadScope,
    publication: SourcePublicationLease,
    platform: DataSourcePlatform,
}

pub(crate) struct ExtractionAdmission {
    buffers: source_kernel::resources::Workspace,
    _e01: Option<std::sync::Arc<evidence_access::source_runtime::E01AnalysisPlan>>,
}

impl ExtractionAdmission {
    pub(crate) fn pool(&self) -> source_kernel::resources::ResourcePool {
        self.buffers.pool()
    }
}

impl<'case> AnalysisInput<'case> {
    pub fn new(
        case_connection: &'case mut CaseWriteSession,
        source_connection: &'case mut SourceWriteSession,
        case_root: &'case Path,
        scope: SourceReadScope,
        publication: SourcePublicationLease,
        platform: DataSourcePlatform,
    ) -> Result<Self, AnalysisServiceError> {
        publication.require_scope(&scope)?;
        scope.validate_cached()?;
        if !source_connection.is_autocommit() || !case_connection.is_autocommit() {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis input requires autocommit connections".into(),
            ));
        }
        let database = case_connection
            .database_path()
            .ok_or_else(|| AnalysisServiceError::InvalidInput("case connection path".into()))?;
        if database.canonicalize()? != case_root.join("app.db").canonicalize()? {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis case connection differs from its workspace".into(),
            ));
        }
        let case_id = CaseId(scope.source().case_id.clone());
        let source_id = DataSourceId(scope.source().source_id.clone());
        let source_owner = persistence_source::control::source_id(source_connection)?;
        if source_owner.as_deref() != Some(source_id.0.as_str()) {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis source connection differs from its bound scope".into(),
            ));
        }
        let source_database = source_connection
            .database_path()
            .ok_or_else(|| AnalysisServiceError::InvalidInput("source connection path".into()))?;
        if source_database.canonicalize()?
            != persistence_source::control::source_db_path(case_root, &source_id).canonicalize()?
        {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis source connection differs from its workspace".into(),
            ));
        }
        let sources = DataSourceRepo::new(case_connection);
        if sources.case_id(&source_id)? != case_id {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis source belongs to another case".into(),
            ));
        }
        if sources.source_kind(&source_id)? == DataSourceKind::CephFs {
            return Err(AnalysisServiceError::Unsupported(
                "CephFS does not run host-platform artifact extraction".into(),
            ));
        }
        let storage = sources
            .find_storage(&source_id)?
            .ok_or_else(|| AnalysisServiceError::NotFound("Data source", source_id.0.clone()))?;
        if storage.import_state != "ready"
            || DataSourcePlatform::from_storage_str(Some(&storage.platform))
                .map_err(|error| AnalysisServiceError::InvalidInput(error.to_string()))?
                != platform
        {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis platform or source catalog differs from its bound input".into(),
            ));
        }
        Ok(Self {
            case_connection,
            source_connection,
            case_root,
            case_id,
            source_id,
            scope,
            publication,
            platform,
        })
    }

    pub fn case_id(&self) -> &CaseId {
        &self.case_id
    }

    pub fn source_id(&self) -> &DataSourceId {
        &self.source_id
    }

    pub fn platform(&self) -> DataSourcePlatform {
        self.platform
    }

    pub(crate) fn case_connection(&self) -> &CaseWriteSession {
        &*self.case_connection
    }

    pub(crate) fn source_connection(&self) -> &SourceWriteSession {
        &*self.source_connection
    }

    pub(crate) fn case_root(&self) -> &'case Path {
        self.case_root
    }

    pub(crate) fn scope(&self) -> &SourceReadScope {
        &self.scope
    }

    pub(crate) fn publication(&self) -> &SourcePublicationLease {
        &self.publication
    }

    pub(crate) fn validate(&self) -> Result<(), AnalysisServiceError> {
        self.scope.validate_cached()?;
        self.publication.validate_epoch()?;
        Ok(())
    }

    pub(crate) fn with_source_fence<T>(
        &mut self,
        operation: impl FnOnce(&mut SourceWriteSession) -> Result<T, AnalysisServiceError>,
    ) -> Result<T, AnalysisServiceError> {
        self.validate()?;
        self.publication
            .with_source_fence(self.source_connection, operation)
    }

    pub(crate) fn with_case_fence<T>(
        &mut self,
        operation: impl FnOnce(&mut CaseWriteSession) -> Result<T, AnalysisServiceError>,
    ) -> Result<T, AnalysisServiceError> {
        self.validate()?;
        self.publication
            .with_case_fence(self.case_connection, operation)
    }

    pub(crate) fn admit_extraction(
        &self,
        buffer_mib: u64,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<ExtractionAdmission, AnalysisServiceError> {
        super::cancellation::ensure_not_cancelled(cancel)?;
        let sources = DataSourceRepo::new(&*self.case_connection);
        let e01 = if sources.source_kind(&self.source_id)? == DataSourceKind::E01 {
            let path = sources.source_path(&self.source_id)?;
            Some(evidence_access::source_runtime::acquire_e01_analysis_plan(
                Path::new(&path),
                &self.case_id.0,
                cancel,
            )?)
        } else {
            None
        };
        let buffers = self
            .publication
            .resource_pool()
            .workspace_for(
                source_kernel::resources::Resources {
                    bytes: buffer_mib * source_kernel::resources::MIB,
                    ..Default::default()
                },
                cancel,
            )
            .map_err(|error| match error {
                source_kernel::resources::ResourceError::Cancelled => {
                    AnalysisServiceError::Cancelled
                }
                error => AnalysisServiceError::Io(error.into_io()),
            })?;
        Ok(ExtractionAdmission { buffers, _e01: e01 })
    }
}
