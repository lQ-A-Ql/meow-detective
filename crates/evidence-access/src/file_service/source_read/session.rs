use super::{SourceReadContext, SourceReadState};
use crate::file_service::FileServiceError;
use domain::{CaseId, DataSourceId};
use source_kernel::resource_budget::{ResourcePermit, Resources};
use std::path::{Path, PathBuf};

/// Owns one source's connections and caches for a bounded analysis worker.
pub struct SourceReadSession {
    state: SourceReadState,
    source: rusqlite::Connection,
    case: rusqlite::Connection,
    root: PathBuf,
    case_id: CaseId,
    source_id: DataSourceId,
    _reservation: ResourcePermit,
}

impl SourceReadSession {
    pub fn open(
        root: &Path,
        case_id: &CaseId,
        source_id: &DataSourceId,
    ) -> Result<Self, FileServiceError> {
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
        let source =
            source_kernel::source_db::open_registered_source_db_read_only(&case, root, source_id)?;
        Ok(Self {
            state: SourceReadState::default(),
            source,
            case,
            root: root.into(),
            case_id: case_id.clone(),
            source_id: source_id.clone(),
            _reservation: reservation,
        })
    }

    pub fn configured(
        mut self,
        configure: impl for<'a> FnOnce(
            SourceReadContext<'a>,
        ) -> Result<SourceReadContext<'a>, FileServiceError>,
    ) -> Result<Self, FileServiceError> {
        let mut context = configure(self.context())?;
        context.validate_scope()?;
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
            case_id: &self.case_id,
            data_source_id: &self.source_id,
            state: std::mem::take(&mut self.state),
        }
    }
}
