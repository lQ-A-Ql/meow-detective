use std::sync::RwLockWriteGuard;

use crate::{Result, SourceStore};

impl SourceStore {
    pub fn analysis_update_sequence(&self) -> Result<u64> {
        self.database().analysis_update_sequence()
    }

    pub fn analysis_update_fence(
        &self,
        expected_sequence: u64,
    ) -> Result<RwLockWriteGuard<'_, ()>> {
        self.database().analysis_update_fence(expected_sequence)
    }
}
