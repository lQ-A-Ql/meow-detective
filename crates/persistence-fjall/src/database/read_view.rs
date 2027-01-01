use super::*;
use fjall::{OptimisticWriteTx, Readable};
use std::{
    ops::{Deref, RangeBounds},
    sync::Mutex,
};

pub(super) type SharedTransaction = Arc<Mutex<Option<OptimisticWriteTx>>>;

pub(crate) enum ReadView {
    Snapshot(fjall::Snapshot),
    Transaction(SharedTransaction),
}

/// An in-process snapshot identifier. Weak ownership never delays retirement.
pub struct SnapshotIdentity {
    owner: std::sync::Weak<DatabaseState>,
    sequence: u64,
    immutable_epoch: u64,
    catalog: Option<Box<SnapshotIdentity>>,
}

impl SourceReadSnapshot {
    pub fn identity(&self) -> Option<SnapshotIdentity> {
        let ReadView::Snapshot(view) = &self.snapshot else {
            return None;
        };
        Some(SnapshotIdentity {
            owner: Arc::downgrade(&self._owner.inner),
            sequence: view.seqno(),
            immutable_epoch: self.immutable_epoch,
            catalog: match &self.catalog {
                Some(catalog) => Some(Box::new(catalog.identity()?)),
                None => None,
            },
        })
    }
}

impl SnapshotIdentity {
    pub fn matches(&self, snapshot: &SourceReadSnapshot) -> bool {
        let ReadView::Snapshot(view) = &snapshot.snapshot else {
            return false;
        };
        self.sequence == view.seqno()
            && self.immutable_epoch == snapshot.immutable_epoch
            && self.owner.ptr_eq(&Arc::downgrade(&snapshot._owner.inner))
            && match (&self.catalog, &snapshot.catalog) {
                (Some(expected), Some(current)) => expected.matches(current),
                (None, None) => true,
                _ => false,
            }
    }
}

impl ReadView {
    pub(crate) fn contains_key(&self, keyspace: &Keyspace, key: &[u8]) -> fjall::Result<bool> {
        match self {
            Self::Snapshot(snapshot) => snapshot.contains_key(keyspace, key),
            Self::Transaction(transaction) => transaction
                .lock()
                .expect("transaction lock is valid")
                .as_ref()
                .expect("transaction is active")
                .contains_key(keyspace, key),
        }
    }

    pub(crate) fn get(
        &self,
        keyspace: &Keyspace,
        key: &[u8],
    ) -> fjall::Result<Option<fjall::Slice>> {
        match self {
            Self::Snapshot(snapshot) => snapshot.get(keyspace, key),
            Self::Transaction(transaction) => transaction
                .lock()
                .expect("transaction lock is valid")
                .as_ref()
                .expect("transaction is active")
                .get(keyspace, key),
        }
    }

    pub(crate) fn range<K: AsRef<[u8]>, R: RangeBounds<K>>(
        &self,
        keyspace: &Keyspace,
        bounds: R,
    ) -> fjall::Iter {
        match self {
            Self::Snapshot(snapshot) => snapshot.range(keyspace, bounds),
            Self::Transaction(transaction) => transaction
                .lock()
                .expect("transaction lock is valid")
                .as_ref()
                .expect("transaction is active")
                .range(keyspace, bounds),
        }
    }

    pub(crate) fn prefix(&self, keyspace: &Keyspace, prefix: &[u8]) -> fjall::Iter {
        match self {
            Self::Snapshot(snapshot) => snapshot.prefix(keyspace, prefix),
            Self::Transaction(transaction) => transaction
                .lock()
                .expect("transaction lock is valid")
                .as_ref()
                .expect("transaction is active")
                .prefix(keyspace, prefix),
        }
    }
}

pub(crate) struct TransactionReadView(SourceReadSnapshot);

impl TransactionReadView {
    pub(super) fn new(database: &SourceDatabase, transaction: SharedTransaction) -> Self {
        let immutable_epoch = database.immutable_epoch();
        Self(SourceReadSnapshot {
            snapshot: ReadView::Transaction(transaction),
            keyspaces: database.inner.keyspaces.clone(),
            catalog: database
                .inner
                .catalog
                .as_ref()
                .map(|base| Box::new(base.database().read_snapshot())),
            immutable_epoch,
            _owner: database.clone(),
        })
    }
}

impl Deref for TransactionReadView {
    type Target = SourceReadSnapshot;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Clone)]
pub struct SourceReadHandle {
    database: SourceDatabase,
}

impl SourceReadHandle {
    pub fn path(&self) -> &Path {
        self.database.path()
    }
    pub fn read_snapshot(&self) -> SourceReadSnapshot {
        self.database.read_snapshot()
    }

    pub fn read_raw(
        &self,
        snapshot: &SourceReadSnapshot,
        keyspace: KeyspaceName,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>> {
        snapshot.get(keyspace, key)
    }

    pub fn read_envelope(
        &self,
        snapshot: &SourceReadSnapshot,
        keyspace: KeyspaceName,
        key: &[u8],
    ) -> Result<Option<crate::VersionedEnvelope>> {
        self.read_raw(snapshot, keyspace, key)?
            .map(|value| crate::VersionedEnvelope::decode(&value))
            .transpose()
    }

    pub(crate) fn database(&self) -> &SourceDatabase {
        &self.database
    }
}

impl SourceDatabase {
    pub fn read_handle(&self) -> SourceReadHandle {
        SourceReadHandle {
            database: self.clone(),
        }
    }
}
