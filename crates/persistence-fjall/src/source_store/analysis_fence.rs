use std::sync::{atomic::Ordering, RwLockWriteGuard};

use crate::{FjallStorageError, Result, SourceStore};

impl SourceStore {
    pub fn analysis_update_sequence(&self) -> Result<u64> {
        let database = &self.database().inner;
        let _permit = database
            .lifecycle
            .read()
            .map_err(|_| FjallStorageError::LockPoisoned)?;
        self.database().ensure_regular_write()?;
        Ok(database.analysis_epoch.load(Ordering::Acquire))
    }

    pub fn analysis_update_fence(
        &self,
        expected_sequence: u64,
    ) -> Result<RwLockWriteGuard<'_, ()>> {
        let database = &self.database().inner;
        let permit = database
            .lifecycle
            .write()
            .map_err(|_| FjallStorageError::LockPoisoned)?;
        self.database().ensure_regular_write()?;
        if database.analysis_epoch.load(Ordering::Acquire) != expected_sequence {
            return Err(FjallStorageError::WriteConflict);
        }
        Ok(permit)
    }
}
