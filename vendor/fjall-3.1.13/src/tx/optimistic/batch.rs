use super::{conflict_manager::ConflictManager, oracle::CommitOutcome, OptimisticTxDatabase};
use crate::{Keyspace, PersistMode, UserKey, UserValue};

/// An atomic write-only batch sharing the database transaction conflict history.
pub struct WriteBatch {
    database: OptimisticTxDatabase,
    batch: crate::OwnedWriteBatch,
}

impl WriteBatch {
    pub(super) fn new(database: OptimisticTxDatabase) -> Self {
        let batch = database.inner.batch();
        Self { database, batch }
    }

    pub(super) fn with_capacity(database: OptimisticTxDatabase, capacity: usize) -> Self {
        let batch = crate::OwnedWriteBatch::with_capacity(database.inner.clone(), capacity);
        Self { database, batch }
    }

    /// Sets journal persistence for the committed batch.
    #[must_use]
    pub fn durability(mut self, mode: Option<PersistMode>) -> Self {
        self.batch = self.batch.durability(mode);
        self
    }

    /// Inserts a key-value pair into the batch.
    pub fn insert<K: Into<UserKey>, V: Into<UserValue>>(
        &mut self,
        keyspace: &Keyspace,
        key: K,
        value: V,
    ) {
        self.batch.insert(keyspace, key, value);
    }

    /// Removes a key in the batch.
    pub fn remove<K: Into<UserKey>>(&mut self, keyspace: &Keyspace, key: K) {
        self.batch.remove(keyspace, key);
    }

    /// Commits every action atomically and registers written keys for concurrent transactions.
    ///
    /// # Errors
    /// Returns an error if journal persistence or storage access fails.
    pub fn commit(self) -> crate::Result<()> {
        if self.batch.is_empty() {
            return Ok(());
        }
        let conflicts = ConflictManager::default();
        conflicts.mark_conflicts(
            self.batch
                .data
                .iter()
                .map(|item| (item.keyspace.id, item.key.clone())),
        );
        let instant = self.database.oracle.snapshot_tracker.get();
        match self
            .database
            .oracle
            .with_commit(instant, conflicts, || self.batch.commit())?
        {
            CommitOutcome::Ok => Ok(()),
            CommitOutcome::Aborted(error) => Err(error),
            CommitOutcome::Conflicted => unreachable!("a write-only batch has no read conflicts"),
        }
    }
}
