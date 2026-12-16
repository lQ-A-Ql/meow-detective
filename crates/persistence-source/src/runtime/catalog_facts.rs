//! Indexed catalog facts available through read-only source capabilities.
use super::{ReadOnlySourceStorageHandle, StorageRuntimeError};
use persistence_fjall::{CatalogPage, CatalogRecordStore, SourceReadSnapshot};

impl ReadOnlySourceStorageHandle {
    #[allow(clippy::too_many_arguments)]
    pub fn catalog_facts_by_name(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        name: &str,
        exact: bool,
        cursor: Option<&[u8]>,
        limit: usize,
    ) -> Result<CatalogPage, StorageRuntimeError> {
        CatalogRecordStore::from_source_store(self.store().clone())
            .facts_by_name(snapshot, source, name, exact, cursor, limit)
            .map_err(StorageRuntimeError::Source)
    }

    pub fn catalog_facts_by_path_prefix(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        path: &str,
        cursor: Option<&[u8]>,
        limit: usize,
    ) -> Result<CatalogPage, StorageRuntimeError> {
        CatalogRecordStore::from_source_store(self.store().clone())
            .facts_by_path_prefix(snapshot, source, path, cursor, limit)
            .map_err(StorageRuntimeError::Source)
    }
}

impl ReadOnlySourceStorageHandle {
    #[allow(clippy::too_many_arguments)]
    pub fn catalog_list_all_bounded(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        cursor: Option<&[u8]>,
        direction: persistence_fjall::ScanDirection,
        limit: usize,
        max_bytes: usize,
    ) -> Result<CatalogPage, StorageRuntimeError> {
        CatalogRecordStore::from_source_store(self.store().clone())
            .list_all_bounded(snapshot, source, cursor, direction, limit, max_bytes)
            .map_err(StorageRuntimeError::Source)
    }
}

impl ReadOnlySourceStorageHandle {
    pub fn catalog_list_by_id(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        after_id: Option<&str>,
        limit: usize,
    ) -> Result<CatalogPage, StorageRuntimeError> {
        CatalogRecordStore::from_source_store(self.store().clone())
            .list_by_id(snapshot, source, after_id, limit)
            .map_err(StorageRuntimeError::Source)
    }
}
