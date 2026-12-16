use super::cache_limits;
use super::{SourceReadContext, SourceReadState};
use crate::file_service::FileServiceError;
use domain::DataSourceId;
use persistence_source::SourceReadAccess;
use persistence_sqlite::CaseReadAccess;
use source_kernel::resource_budget::ResourcePermit;
use source_kernel::source_runtime::read_scope::SourceReadScope;
use std::path::{Path, PathBuf};

/// Owns one source's connections and caches for a bounded analysis worker.
pub struct SourceReadSession {
    state: SourceReadState,
    source: persistence_source::SourceReadSession,
    case: persistence_sqlite::CaseReadSession,
    root: PathBuf,
    read_scope: SourceReadScope,
    _reservation: ResourcePermit,
}

#[cfg(test)]
#[path = "../../../tests/unit/file_service/source_read/session.rs"]
mod tests;

impl SourceReadSession {
    pub fn open_bound(root: &Path, read_scope: SourceReadScope) -> Result<Self, FileServiceError> {
        read_scope.validate_cached()?;
        let source_id = DataSourceId(read_scope.source().source_id.clone());
        let reservation = source_kernel::resource_budget::global_pool()
            .acquire(cache_limits::reservation(), None)
            .map_err(|error| FileServiceError::Io(error.into_io()))?;
        let case = persistence_sqlite::CaseReadSession::open(&root.join("app.db"))?;
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&case)
            .require_current(read_scope.source())?;
        let source = match read_scope.generation_name() {
            Some(generation) => persistence_source::SourceReadSession::open_registered_generation(
                &case, root, &source_id, generation,
            )?,
            None => {
                let mut source = persistence_source::SourceReadSession::open_registered(
                    &case, root, &source_id,
                )?;
                source.begin_snapshot()?;
                source
            }
        };
        read_scope.validate_cached()?;
        Ok(Self {
            state: SourceReadState::default(),
            source,
            case,
            root: root.into(),
            read_scope,
            _reservation: reservation,
        })
    }

    pub fn configured(
        mut self,
        configure: impl for<'a> FnOnce(
            SourceReadContext<'a>,
        ) -> Result<SourceReadContext<'a>, FileServiceError>,
    ) -> Result<Self, FileServiceError> {
        let scope = self.read_scope.clone();
        let context = configure(self.context())?;
        context.require_read_scope(&scope)?;
        self.state = context.state;
        Ok(self)
    }

    pub fn with_context<T>(
        &mut self,
        read: impl FnOnce(&mut SourceReadContext<'_>) -> Result<T, FileServiceError>,
    ) -> Result<T, FileServiceError> {
        let mut context = self.context();
        let result = read(&mut context);
        self.state = context.state;
        result
    }

    pub fn filesystem_read_metrics(&self) -> evidence_core::FileSystemReadMetrics {
        self.state.filesystem_read_metrics()
    }

    fn context(&mut self) -> SourceReadContext<'_> {
        SourceReadContext {
            source_conn: self.source.read(),
            case_conn: self.case.read(),
            case_root: &self.root,
            case_id: domain::CaseId(self.read_scope.source().case_id.clone()),
            data_source_id: DataSourceId(self.read_scope.source().source_id.clone()),
            read_scope: self.read_scope.clone(),
            state: std::mem::take(&mut self.state),
        }
    }
}
