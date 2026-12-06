use super::{ReadOnlySourceStorageHandle, StorageRuntimeError};
use crate::fjall::{SourceReadSnapshot, TimelinePage, TimelineRecordStore};

impl ReadOnlySourceStorageHandle {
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
                    StorageRuntimeError::Source(crate::fjall::FjallStorageError::InvalidEnvelope(
                        "page bytes exceed platform range".into(),
                    ))
                })?,
            )
            .map_err(Into::into)
    }
}
