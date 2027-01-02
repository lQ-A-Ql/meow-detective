use super::{DatabaseState, FjallStorageError, Result, SourceDatabase, SourceReadSnapshot};

impl DatabaseState {
    /// Only the visibility change needs exclusion. Planning and disjoint
    /// append-only batches can run concurrently with snapshot acquisition.
    pub(super) fn commit_with_meta_epoch(
        &self,
        changes_meta: bool,
        commit: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        if !changes_meta {
            return commit();
        }
        let mut epoch = self
            .meta_mutation_epoch
            .write()
            .map_err(|_| FjallStorageError::LockPoisoned)?;
        commit()?;
        *epoch += 1;
        Ok(())
    }
}

impl SourceDatabase {
    /// Hold the mutable Meta generation stable across an external commit.
    pub fn hold_meta_epoch(&self) -> Result<std::sync::RwLockReadGuard<'_, u64>> {
        self.inner
            .meta_mutation_epoch
            .read()
            .map_err(|_| FjallStorageError::LockPoisoned)
    }

    pub fn meta_mutation_epoch(&self) -> u64 {
        *self.inner.meta_mutation_epoch.read().expect("meta epoch")
    }

    /// The epoch identifies the mutable Meta contents visible in this snapshot.
    pub fn read_meta_snapshot(&self) -> (u64, SourceReadSnapshot) {
        let epoch = self.inner.meta_mutation_epoch.read().expect("meta epoch");
        (*epoch, self.read_snapshot())
    }
}
