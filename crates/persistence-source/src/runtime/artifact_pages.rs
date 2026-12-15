use persistence_fjall::{ArtifactPage, ArtifactRecordStore, FjallStorageError, SourceReadSnapshot};

use super::{ReadOnlySourceStorageHandle, StorageRuntimeError};

impl ReadOnlySourceStorageHandle {
    pub fn artifact_list_by_source_bounded(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        cursor: Option<&[u8]>,
        page_rows: u32,
        page_bytes: u64,
    ) -> Result<ArtifactPage, StorageRuntimeError> {
        ArtifactRecordStore::from_source_store(self.store().clone())
            .list_by_source_bounded(
                snapshot,
                source_id,
                cursor,
                page_rows as usize,
                usize::try_from(page_bytes).map_err(|_| {
                    StorageRuntimeError::Source(FjallStorageError::InvalidEnvelope(
                        "page bytes exceed platform range".into(),
                    ))
                })?,
            )
            .map_err(StorageRuntimeError::Source)
    }
}
