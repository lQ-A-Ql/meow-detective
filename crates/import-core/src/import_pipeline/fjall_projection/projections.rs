use persistence_source::fjall::{
    ArtifactRecordStore, PersistMode, ScanDirection, SourceStore, TimelineRecordStore,
};
use rusqlite::Connection;
use source_kernel::storage_runtime::ReadWriteSourceStorageHandle;
use std::sync::Arc;
use transport::CommandError;

const PAGE_SIZE: usize = 512;

fn origin(connection: &Connection, source_id: &str) -> Result<Arc<SourceStore>, CommandError> {
    let owner = persistence_source::detail::source_id(connection)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    if owner.as_deref() != Some(source_id) {
        return Err(CommandError::internal(
            "source generation owner does not match projection source",
        ));
    }
    persistence_source::detail::open_store(connection)
        .map_err(|error| CommandError::internal(error.to_string()))?
        .ok_or_else(|| CommandError::internal("source generation is missing"))
}

pub(super) fn mirror_artifact_records_only(
    connection: &Connection,
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<(), CommandError> {
    let store = origin(connection, source_id)?;
    if store.database().path() == source.source_store().database().path() {
        return Ok(());
    }
    let records = ArtifactRecordStore::from_source_store((*store).clone());
    let snapshot = records.read_snapshot();
    let mut cursor = None;
    loop {
        let page = records
            .list_by_source(
                &snapshot,
                source_id,
                cursor.as_deref(),
                ScanDirection::Forward,
                PAGE_SIZE,
            )
            .map_err(|error| CommandError::internal(error.to_string()))?;
        source
            .artifact_upsert_batch(&page.records, PersistMode::Buffer)
            .map_err(|error| CommandError::internal(error.to_string()))?;
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(())
}

pub(super) fn mirror_timeline(
    connection: &Connection,
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<(), CommandError> {
    let store = origin(connection, source_id)?;
    if store.database().path() == source.source_store().database().path() {
        return Ok(());
    }
    let records = TimelineRecordStore::from_source_store((*store).clone());
    let snapshot = records.read_snapshot();
    let mut cursor = None;
    loop {
        let page = records
            .scan_by_source(&snapshot, source_id, cursor.as_deref(), PAGE_SIZE)
            .map_err(|error| CommandError::internal(error.to_string()))?;
        source
            .timeline_upsert_batch(&page.records, PersistMode::Buffer)
            .map_err(|error| CommandError::internal(error.to_string()))?;
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(())
}
