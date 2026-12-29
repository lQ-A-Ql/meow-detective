use domain::DataSourceId;
pub use persistence_source::store::PartitionRecord;
use persistence_source::{SourceReadAccess, SourceReadView, SourceWriteAccess};
use persistence_sqlite::DbError;
use persistence_sqlite::DbResult;

pub struct PartitionQueryRepo<'a> {
    scope: SourceReadView<'a>,
}

impl<'a> PartitionQueryRepo<'a> {
    pub fn new(connection: &'a (impl SourceReadAccess + ?Sized)) -> Self {
        Self {
            scope: connection.read(),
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
        source_partition_records(&self.scope, data_source_id)?.ok_or_else(|| {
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

fn storage_error(error: persistence_source::runtime::StorageRuntimeError) -> DbError {
    DbError::System(error.to_string())
}
