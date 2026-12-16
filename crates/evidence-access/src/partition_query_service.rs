use domain::DataSourceId;
pub use persistence_source::store::PartitionRecord;
use persistence_source::{SourceReadAccess, SourceReadView, SourceWriteAccess};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationState;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseReadView;
use persistence_sqlite::DbError;
use persistence_sqlite::DbResult;
use std::path::{Path, PathBuf};

pub struct PartitionQueryRepo<'a> {
    scope: PartitionQueryScope<'a>,
}

enum PartitionQueryScope<'a> {
    Source(SourceReadView<'a>),
    Case(CaseReadView<'a>),
}

impl<'a> PartitionQueryRepo<'a> {
    pub fn new(connection: &'a (impl SourceReadAccess + ?Sized)) -> Self {
        Self {
            scope: PartitionQueryScope::Source(connection.read()),
        }
    }

    /// Query the case's active import build, or its registered published source.
    pub fn from_case(connection: &'a (impl CaseReadAccess + ?Sized)) -> Self {
        Self {
            scope: PartitionQueryScope::Case(connection.read()),
        }
    }

    pub fn find_by_data_source(&self, data_source_id: &str) -> DbResult<Vec<PartitionRecord>> {
        self.source_records(data_source_id)
    }

    pub fn find_by_data_source_and_index(
        &self,
        data_source_id: &str,
        partition_index: usize,
    ) -> DbResult<Option<PartitionRecord>> {
        Ok(self
            .source_records(data_source_id)?
            .into_iter()
            .find(|record| record.partition_index as usize == partition_index))
    }

    pub fn count_by_data_source(&self, data_source_id: &str) -> DbResult<u64> {
        Ok(self.source_records(data_source_id)?.len() as u64)
    }

    pub fn source_records(&self, data_source_id: &str) -> DbResult<Vec<PartitionRecord>> {
        let records = match &self.scope {
            PartitionQueryScope::Source(source) => source_partition_records(source, data_source_id),
            PartitionQueryScope::Case(case) => case_partition_records(case, data_source_id),
        }?;
        records.ok_or_else(|| {
            DbError::System(format!(
                "Fjall partition records are unavailable for data source '{data_source_id}'"
            ))
        })
    }

    pub fn mark_catalog_ready(
        connection: &(impl SourceWriteAccess + ?Sized),
        data_source_id: &str,
        partition_index: u32,
        filesystem: &str,
    ) -> DbResult<bool> {
        let source = persistence_source::runtime::open_source_for_build(
            connection,
            &DataSourceId(data_source_id.to_owned()),
        )
        .map_err(storage_error)?;
        source
            .partition_mark_catalog_ready(
                data_source_id,
                partition_index,
                filesystem,
                persistence_source::store::PersistMode::SyncAll,
            )
            .map_err(storage_error)
    }
}

fn source_partition_records(
    connection: &(impl SourceReadAccess + ?Sized),
    source_id: &str,
) -> DbResult<Option<Vec<PartitionRecord>>> {
    if persistence_source::control::source_id(connection)?.as_deref() != Some(source_id) {
        return Err(DbError::System(
            "Source partition owner does not match the request".into(),
        ));
    }
    let source = persistence_source::runtime::open_source_for_read(connection)?;
    let snapshot = source.snapshot();
    if source
        .source_projection_complete(&snapshot, source_id)
        .map_err(storage_error)?
        || source
            .partition_projection_complete(&snapshot, source_id)
            .map_err(storage_error)?
    {
        return read_partition_pages(&source, &snapshot, source_id).map(Some);
    }
    Ok(None)
}

fn case_partition_records(
    connection: &(impl CaseReadAccess + ?Sized),
    source_id: &str,
) -> DbResult<Option<Vec<PartitionRecord>>> {
    let Some(case_root) = connection.case_root()? else {
        return Ok(None);
    };
    let source_id = DataSourceId(source_id.to_owned());
    let sources = DataSourceRepo::new(connection);
    let Some(storage) = sources.find_storage(&source_id)? else {
        return Ok(None);
    };
    let case_id = sources.case_id(&source_id)?;
    if let Some(build_root) =
        active_import_storage_root(connection, &case_root, &case_id.0, &source_id)?
    {
        if !build_root.is_dir() {
            return Err(DbError::System(format!(
                "active Fjall import build is missing for data source '{}'",
                source_id.0
            )));
        }
        let source = persistence_source::runtime::ReadOnlyStorageRuntime::open(&build_root)
            .map_err(storage_error)?
            .source();
        let snapshot = source.snapshot();
        return read_partition_pages(&source, &snapshot, &source_id.0).map(Some);
    }
    let source = persistence_source::SourceReadSession::open_registered_with_storage(
        &case_root, &source_id, &storage,
    )?;
    source_partition_records(&source, &source_id.0)
}

fn read_partition_pages(
    source: &persistence_source::runtime::ReadOnlySourceStorageHandle,
    snapshot: &persistence_source::store::SourceReadSnapshot,
    source_id: &str,
) -> DbResult<Vec<PartitionRecord>> {
    let mut cursor = None;
    let mut records = Vec::new();
    loop {
        let page = source
            .partition_list_by_source(
                snapshot,
                source_id,
                cursor.as_deref(),
                persistence_source::store::ScanDirection::Forward,
                256,
            )
            .map_err(storage_error)?;
        records.extend(page.records);
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(records);
        }
    }
}

fn active_import_storage_root(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
    source_id: &DataSourceId,
) -> DbResult<Option<PathBuf>> {
    let mut active = StorageControlRepo::new(connection)
        .list_open_operations(case_id)?
        .into_iter()
        .filter(|operation| {
            operation.source_id.as_deref() == Some(source_id.0.as_str())
                && operation.operation_kind == "source_import"
                && matches!(
                    operation.state,
                    StorageOperationState::Planned | StorageOperationState::Running
                )
        });
    let Some(operation) = active.next() else {
        return Ok(None);
    };
    if active.next().is_some() {
        return Err(DbError::System(format!(
            "multiple source imports are active for data source '{}'",
            source_id.0
        )));
    }
    let layout = persistence_source::store::SourceBuildLayout::for_case_source(
        case_root,
        &source_id.0,
        &operation.attempt_id,
    )
    .map_err(|error| DbError::System(error.to_string()))?;
    Ok(Some(layout.build_path()))
}

fn storage_error(error: persistence_source::runtime::StorageRuntimeError) -> DbError {
    DbError::System(error.to_string())
}
