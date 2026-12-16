//! Read-scope consistency checks used during generation cloning and publication.
use super::{ReadOnlySourceStorageHandle, StorageRuntimeError};
use std::sync::RwLockWriteGuard;

impl ReadOnlySourceStorageHandle {
    pub fn analysis_update_sequence(&self) -> Result<u64, StorageRuntimeError> {
        self.store()
            .analysis_update_sequence()
            .map_err(StorageRuntimeError::Source)
    }

    pub fn analysis_update_fence(
        &self,
        expected_sequence: u64,
    ) -> Result<RwLockWriteGuard<'_, ()>, StorageRuntimeError> {
        self.store()
            .analysis_update_fence(expected_sequence)
            .map_err(StorageRuntimeError::Source)
    }

    pub fn catalog_update_sequence(&self) -> Result<u64, StorageRuntimeError> {
        self.store()
            .catalog_update_sequence()
            .map_err(StorageRuntimeError::Source)
    }

    pub fn catalog_update_fence(
        &self,
        expected_sequence: u64,
    ) -> Result<RwLockWriteGuard<'_, ()>, StorageRuntimeError> {
        self.store()
            .catalog_update_fence(expected_sequence)
            .map_err(StorageRuntimeError::Source)
    }
}
