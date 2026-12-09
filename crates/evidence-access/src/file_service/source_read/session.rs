use super::{SourceReadContext, SourceReadState};
use crate::file_service::FileServiceError;
use domain::DataSourceId;
use source_kernel::resource_budget::{ResourcePermit, Resources};
use source_kernel::source_runtime::read_scope::SourceReadScope;
use std::path::{Path, PathBuf};

/// Owns one source's connections and caches for a bounded analysis worker.
pub struct SourceReadSession {
    state: SourceReadState,
    source: rusqlite::Connection,
    case: rusqlite::Connection,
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
            .acquire(
                Resources {
                    bytes: 64 * 1024,
                    handles: 2,
                    ..Default::default()
                },
                None,
            )
            .map_err(|error| FileServiceError::Io(error.into_io()))?;
        let case = persistence_sqlite::open_existing_case_read_only(&root.join("app.db"))?;
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&case)
            .require_current(read_scope.source())?;
        let source = persistence_source::control::open_registered_source_db_read_only(
            &case, root, &source_id,
        )?;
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
            source_conn: &self.source,
            case_conn: &self.case,
            case_root: &self.root,
            case_id: domain::CaseId(self.read_scope.source().case_id.clone()),
            data_source_id: DataSourceId(self.read_scope.source().source_id.clone()),
            read_scope: self.read_scope.clone(),
            state: std::mem::take(&mut self.state),
        }
    }
}
