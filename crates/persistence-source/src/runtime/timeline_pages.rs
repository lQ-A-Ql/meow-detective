use super::{ReadOnlySourceStorageHandle, StorageRuntimeError};
use persistence_fjall::{
    FjallStorageError, SourceReadSnapshot, TimelinePage, TimelineRecord, TimelineRecordStore,
};

impl ReadOnlySourceStorageHandle {
    pub fn require_timeline_page_parents(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        records: &[TimelineRecord],
    ) -> Result<(), StorageRuntimeError> {
        TimelineRecordStore::from_source_store(self.store().clone())
            .require_page_parents(snapshot, source, records)
            .map_err(Into::into)
    }

    pub fn timeline_scan_by_source_bounded(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        cursor: Option<&[u8]>,
        rows: usize,
        bytes: u64,
    ) -> Result<TimelinePage, StorageRuntimeError> {
        TimelineRecordStore::from_source_store(self.store().clone())
            .scan_by_source_bounded(
                snapshot,
                source,
                cursor,
                rows,
                usize::try_from(bytes).map_err(|_| {
                    StorageRuntimeError::Source(FjallStorageError::InvalidEnvelope(
                        "page bytes exceed platform range".into(),
                    ))
                })?,
            )
            .map_err(Into::into)
    }
}
