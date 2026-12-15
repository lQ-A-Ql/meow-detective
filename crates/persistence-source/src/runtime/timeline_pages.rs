use super::{ReadOnlySourceStorageHandle, StorageRuntimeError};
use persistence_fjall::{
    FjallStorageError, SegmentLimits, SourceReadSnapshot, TimelinePage, TimelineParentMembership,
    TimelineRecordStore,
};

impl ReadOnlySourceStorageHandle {
    pub fn timeline_parent_membership(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        rows: usize,
        bytes: u64,
        cancel: &std::sync::atomic::AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> Result<TimelineParentMembership, StorageRuntimeError> {
        let directory = self
            .source_root()
            .parent()
            .ok_or_else(|| StorageRuntimeError::InvalidRoot(self.source_root().into()))?;
        TimelineRecordStore::from_source_store(self.store().clone())
            .prepare_parent_membership(
                snapshot,
                source,
                directory,
                SegmentLimits {
                    max_records: rows,
                    max_bytes: bytes,
                },
                cancel,
                deadline_unix_ms,
            )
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
