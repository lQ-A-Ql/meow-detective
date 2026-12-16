use super::{ReadOnlySourceStorageHandle, ReadWriteSourceStorageHandle, StorageRuntimeError};
use persistence_fjall::{PersistMode, SourceReadSnapshot, TimelineRecord, TimelineRecordStore};

impl ReadOnlySourceStorageHandle {
    pub fn timeline_counts_ready(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
    ) -> Result<bool, StorageRuntimeError> {
        TimelineRecordStore::from_source_store(self.store().clone())
            .counts_ready(snapshot, source_id)
            .map_err(StorageRuntimeError::Source)
    }

    pub fn timeline_count_by_time(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        start: Option<chrono::DateTime<chrono::Utc>>,
        end: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<u64, StorageRuntimeError> {
        TimelineRecordStore::from_source_store(self.store().clone())
            .count_by_time(snapshot, source_id, start, end)
            .map_err(StorageRuntimeError::Source)
    }

    pub fn timeline_count_by_type(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        event_type: &str,
        start: Option<chrono::DateTime<chrono::Utc>>,
        end: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<u64, StorageRuntimeError> {
        TimelineRecordStore::from_source_store(self.store().clone())
            .count_by_type(snapshot, source_id, event_type, start, end)
            .map_err(StorageRuntimeError::Source)
    }
}

impl ReadWriteSourceStorageHandle {
    pub fn timeline_counts_ready(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
    ) -> Result<bool, StorageRuntimeError> {
        TimelineRecordStore::from_source_store(self.source_store().clone())
            .counts_ready(snapshot, source_id)
            .map_err(StorageRuntimeError::Source)
    }

    pub fn timeline_rebuild_count_indexes_with_control(
        &self,
        source_id: &str,
        mode: PersistMode,
        cancel: &std::sync::atomic::AtomicBool,
        progress: impl FnMut(u64),
    ) -> Result<(), StorageRuntimeError> {
        TimelineRecordStore::from_source_store(self.source_store().clone())
            .rebuild_count_indexes_with_control(source_id, mode, cancel, progress)
            .map_err(StorageRuntimeError::Source)
    }

    pub fn timeline_upsert_batch(
        &self,
        records: &[TimelineRecord],
        mode: PersistMode,
    ) -> Result<(), StorageRuntimeError> {
        TimelineRecordStore::from_source_store(self.source_store().clone())
            .upsert_batch(records, mode)
            .map_err(StorageRuntimeError::Source)
    }

    pub fn timeline_delete_batch(
        &self,
        source_id: &str,
        ids: &[String],
        mode: PersistMode,
    ) -> Result<usize, StorageRuntimeError> {
        TimelineRecordStore::from_source_store(self.source_store().clone())
            .delete_batch(source_id, ids, mode)
            .map_err(StorageRuntimeError::Source)
    }
}

impl ReadOnlySourceStorageHandle {
    pub fn timeline_list_by_cluster(
        &self,
        snapshot: &persistence_fjall::SourceReadSnapshot,
        source_id: &str,
        cursor: Option<&[u8]>,
        direction: persistence_fjall::ScanDirection,
        limit: usize,
    ) -> Result<persistence_fjall::TimelinePage, StorageRuntimeError> {
        TimelineRecordStore::from_source_store(self.store().clone())
            .list_by_cluster(snapshot, source_id, cursor, direction, limit)
            .map_err(StorageRuntimeError::Source)
    }
}
