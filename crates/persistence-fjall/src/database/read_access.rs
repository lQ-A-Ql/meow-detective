use crate::{Result, SourceDatabase, SourceGenerationManifest, SourceReadHandle};
use std::sync::{atomic::Ordering, RwLockWriteGuard};

impl SourceReadHandle {
    pub fn generation_manifest(&self, source: &str) -> Result<SourceGenerationManifest> {
        crate::read_source_generation_manifest_at_path(self.path(), source)
    }

    pub fn analysis_update_sequence(&self) -> Result<u64> {
        self.database().analysis_update_sequence()
    }

    pub fn analysis_update_fence(&self, sequence: u64) -> Result<RwLockWriteGuard<'_, ()>> {
        self.database().analysis_update_fence(sequence)
    }

    pub fn catalog_update_sequence(&self) -> Result<u64> {
        self.database().catalog_update_sequence()
    }

    pub fn catalog_update_fence(&self, sequence: u64) -> Result<RwLockWriteGuard<'_, ()>> {
        self.database().catalog_update_fence(sequence)
    }
}

impl SourceDatabase {
    pub(crate) fn analysis_update_sequence(&self) -> Result<u64> {
        let _permit = self
            .inner
            .lifecycle
            .read()
            .map_err(|_| crate::FjallStorageError::LockPoisoned)?;
        self.ensure_regular_write()?;
        Ok(self.inner.analysis_epoch.load(Ordering::Acquire))
    }

    pub(crate) fn analysis_update_fence(&self, expected: u64) -> Result<RwLockWriteGuard<'_, ()>> {
        let permit = self
            .inner
            .lifecycle
            .write()
            .map_err(|_| crate::FjallStorageError::LockPoisoned)?;
        self.ensure_regular_write()?;
        if self.inner.analysis_epoch.load(Ordering::Acquire) != expected {
            return Err(crate::FjallStorageError::WriteConflict);
        }
        Ok(permit)
    }

    pub(crate) fn catalog_update_sequence(&self) -> Result<u64> {
        let _permit = self
            .inner
            .lifecycle
            .read()
            .map_err(|_| crate::FjallStorageError::LockPoisoned)?;
        self.ensure_regular_write()?;
        Ok(self.visible_sequence())
    }

    pub(crate) fn catalog_update_fence(&self, expected: u64) -> Result<RwLockWriteGuard<'_, ()>> {
        let permit = self
            .inner
            .lifecycle
            .write()
            .map_err(|_| crate::FjallStorageError::LockPoisoned)?;
        self.ensure_regular_write()?;
        if self.visible_sequence() != expected {
            return Err(crate::FjallStorageError::WriteConflict);
        }
        Ok(permit)
    }
}
