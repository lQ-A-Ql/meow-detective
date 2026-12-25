use crate::{
    errors::{FjallStorageError, Result},
    instrumentation::{
        record_database_open, record_persist, record_point_read, record_write_batch,
    },
    keyspaces::{open_keyspaces, KeyspaceName},
};
use fjall::Keyspace;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, LazyLock, Mutex, RwLock,
    },
};
mod close;
mod independent;
mod memory_metrics;
mod native_write;
mod read_access;
mod read_view;
mod transaction;
mod write_session;
mod write_stream;
pub(crate) use close::{DatabaseCloseGuard, DatabaseCloseSignal};
pub use memory_metrics::{DatabaseMemoryMetrics, KeyspaceMemoryMetrics};
pub use read_view::SourceReadHandle;
pub(crate) use read_view::TransactionReadView;
pub use write_session::{
    NativeWriteInput, NativeWriteReport, SourceWriteSession, WriteSessionConfig,
};
pub(crate) use write_stream::WriteStream;
pub(crate) const NATIVE_WRITE_INCOMPLETE_FILE: &str = "native-write-incomplete";

/// Selects which process-wide block cache a default-sized database joins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockCachePool {
    Sources,
    LineageArchives,
}

#[derive(Debug, Clone)]
pub struct DatabaseConfig {
    pub block_cache_pool: BlockCachePool,
    pub cache_size_bytes: u64,
    pub worker_threads: usize,
    pub max_journaling_size_bytes: u64,
    pub manual_journal_persist: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersistMode {
    Buffer,
    SyncData,
    SyncAll,
}

impl From<PersistMode> for fjall::PersistMode {
    fn from(mode: PersistMode) -> Self {
        match mode {
            PersistMode::Buffer => Self::Buffer,
            PersistMode::SyncData => Self::SyncData,
            PersistMode::SyncAll => Self::SyncAll,
        }
    }
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        static CACHE_BYTES: LazyLock<u64> = LazyLock::new(|| {
            let Ok(mut system) = sysinfo::System::new() else {
                return default_block_cache_bytes(None);
            };
            system.refresh_memory();
            default_block_cache_bytes(Some(system.total_memory()))
        });
        Self {
            block_cache_pool: BlockCachePool::Sources,
            cache_size_bytes: *CACHE_BYTES,
            worker_threads: 4,
            max_journaling_size_bytes: 512 * 1024 * 1024,
            manual_journal_persist: true,
        }
    }
}

impl DatabaseConfig {
    pub fn for_lineage_archive(mut self) -> Self {
        self.block_cache_pool = BlockCachePool::LineageArchives;
        self.cache_size_bytes = lineage_block_cache_bytes();
        self
    }
}

fn lineage_block_cache_bytes() -> u64 {
    (DatabaseConfig::default().cache_size_bytes / 4).max(16 * 1024 * 1024)
}

fn shared_block_cache(config: &DatabaseConfig) -> Option<Arc<fjall::Cache>> {
    static SOURCES: LazyLock<Arc<fjall::Cache>> = LazyLock::new(|| {
        Arc::new(fjall::Cache::with_capacity_bytes(
            DatabaseConfig::default().cache_size_bytes,
        ))
    });
    static LINEAGE: LazyLock<Arc<fjall::Cache>> = LazyLock::new(|| {
        Arc::new(fjall::Cache::with_capacity_bytes(
            lineage_block_cache_bytes(),
        ))
    });
    // Tree IDs are process-wide, including after recovery and reopen.
    match config.block_cache_pool {
        BlockCachePool::Sources
            if config.cache_size_bytes == DatabaseConfig::default().cache_size_bytes =>
        {
            Some(Arc::clone(&SOURCES))
        }
        BlockCachePool::LineageArchives
            if config.cache_size_bytes == lineage_block_cache_bytes() =>
        {
            Some(Arc::clone(&LINEAGE))
        }
        _ => None,
    }
}

fn default_block_cache_bytes(physical_bytes: Option<u64>) -> u64 {
    const MIB: u64 = 1024 * 1024;
    // The larger budget is one process-wide cache, not a reservation per database.
    if physical_bytes.is_some_and(|bytes| bytes >= 30 * 1024 * MIB) {
        256 * MIB
    } else {
        32 * MIB
    }
}

#[derive(Clone)]
pub struct SourceDatabase {
    pub(crate) inner: Arc<DatabaseState>,
}

pub(crate) struct DatabaseState {
    keyspaces: Arc<HashMap<KeyspaceName, Keyspace>>,
    engine: fjall::OptimisticTxDatabase,
    path: PathBuf,
    immutable_epoch: AtomicU64,
    pub(crate) analysis_epoch: AtomicU64,
    pub(crate) lifecycle: RwLock<()>,
    pub(crate) immutable_sealed: AtomicBool,
    session_active: AtomicBool,
    session_failed: AtomicBool,
    pub(crate) catalog: Option<Arc<crate::SourceStore>>,
    pub(crate) verified_catalog: Mutex<Option<(u64, String)>>,
    pub(crate) close: DatabaseCloseGuard,
}

impl SourceDatabase {
    pub fn open(path: impl AsRef<Path>, config: DatabaseConfig) -> Result<Self> {
        let catalog =
            crate::source_generation::catalog_reference::open(path.as_ref(), config.clone())?;
        Self::open_with_catalog(path.as_ref(), config, catalog)
    }

    pub(crate) fn open_with_catalog(
        path: &Path,
        config: DatabaseConfig,
        catalog: Option<Arc<crate::SourceStore>>,
    ) -> Result<Self> {
        std::fs::create_dir_all(path)?;
        let path = path.canonicalize()?;
        if path.join(NATIVE_WRITE_INCOMPLETE_FILE).exists() {
            return Err(FjallStorageError::WriteSessionFailed);
        }
        let builder = fjall::OptimisticTxDatabase::builder(&path)
            .worker_threads(config.worker_threads)
            .max_journaling_size(config.max_journaling_size_bytes)
            .manual_journal_persist(config.manual_journal_persist);
        let builder = if let Some(cache) = shared_block_cache(&config) {
            builder.shared_cache(cache)
        } else {
            builder.cache_size(config.cache_size_bytes)
        };
        let inner = builder.open().map_err(|error| match error {
            fjall::Error::Locked => FjallStorageError::StorageLocked { path: path.clone() },
            other => FjallStorageError::Engine(other),
        })?;
        let keyspaces = open_keyspaces(&inner, config.block_cache_pool)?
            .into_iter()
            .collect();
        record_database_open();
        let sealed = catalog.is_some()
            || path
                .join(crate::source_generation::SOURCE_GENERATION_SEAL_FILE)
                .try_exists()?;
        let close = DatabaseCloseGuard::opened(config.worker_threads, sealed, catalog.is_some());
        Ok(Self {
            inner: Arc::new(DatabaseState {
                engine: inner,
                path,
                keyspaces: Arc::new(keyspaces),
                immutable_epoch: AtomicU64::new(0),
                analysis_epoch: AtomicU64::new(0),
                lifecycle: RwLock::new(()),
                immutable_sealed: AtomicBool::new(sealed),
                session_active: AtomicBool::new(false),
                session_failed: AtomicBool::new(false),
                catalog,
                verified_catalog: Mutex::new(None),
                close,
            }),
        })
    }

    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    pub(crate) fn immutable_epoch(&self) -> u64 {
        self.inner.immutable_epoch.load(Ordering::Acquire)
    }

    /// Identifies changes visible to new snapshots of this database instance.
    pub fn visible_sequence(&self) -> u64 {
        self.inner.engine.inner().visible_seqno()
    }

    pub(crate) fn seal_immutable<T>(
        &self,
        epoch: u64,
        seal: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let _guard = self
            .inner
            .lifecycle
            .write()
            .map_err(|_| FjallStorageError::LockPoisoned)?;
        self.ensure_regular_write()?;
        if self.immutable_epoch() != epoch {
            return Err(FjallStorageError::InvalidEnvelope(
                "verified immutable data changed".into(),
            ));
        }
        let result = seal()?;
        self.inner.immutable_sealed.store(true, Ordering::Release);
        Ok(result)
    }

    pub fn keyspace_names(&self) -> impl Iterator<Item = KeyspaceName> + '_ {
        self.inner.keyspaces.keys().copied()
    }

    pub fn write_batch(
        &self,
        actions: &[WriteAction],
        mode: PersistMode,
    ) -> Result<WriteBatchReceipt> {
        self.write_transaction(mode, |_| Ok(actions.to_vec()))
    }

    /// Move buffered actions into the same transaction used by write_batch.
    /// Once the transaction starts, the buffer is consumed even if it fails;
    /// the caller must abandon or reconstruct that batch on error.
    pub fn drain_write_batch(
        &self,
        actions: &mut Vec<WriteAction>,
        mode: PersistMode,
    ) -> Result<WriteBatchReceipt> {
        let (_, receipt) = self.write_streamed(mode, |_, writer| {
            for action in actions.drain(..) {
                writer.apply(action)?;
            }
            Ok::<_, FjallStorageError>(())
        })?;
        Ok(receipt)
    }

    pub fn persist(&self, mode: PersistMode) -> Result<()> {
        self.inner
            .engine
            .persist(mode.into())
            .map_err(FjallStorageError::from)?;
        record_persist(matches!(mode, PersistMode::SyncAll));
        Ok(())
    }

    pub fn read_snapshot(&self) -> SourceReadSnapshot {
        let immutable_epoch = self.immutable_epoch();
        SourceReadSnapshot {
            snapshot: read_view::ReadView::Snapshot(self.inner.engine.read_tx()),
            keyspaces: Arc::clone(&self.inner.keyspaces),
            catalog: self
                .inner
                .catalog
                .as_ref()
                .map(|base| Box::new(base.database().read_snapshot())),
            immutable_epoch,
            _owner: self.clone(),
        }
    }

    pub(crate) fn ensure_regular_write(&self) -> Result<()> {
        if self.inner.session_failed.load(Ordering::Acquire) {
            return Err(FjallStorageError::WriteSessionFailed);
        }
        if self.inner.session_active.load(Ordering::Acquire) {
            return Err(FjallStorageError::WriteSessionBusy);
        }
        Ok(())
    }
}

pub(crate) fn immutable_keyspace(keyspace: KeyspaceName) -> bool {
    matches!(
        keyspace,
        KeyspaceName::CatalogRecords
            | KeyspaceName::CatalogIndexes
            | KeyspaceName::PartitionRecords
            | KeyspaceName::PartitionIndexes
    )
}

pub(crate) fn analysis_keyspace(keyspace: KeyspaceName) -> bool {
    matches!(
        keyspace,
        KeyspaceName::ArtifactRecords
            | KeyspaceName::ArtifactIndexes
            | KeyspaceName::TimelineRecords
            | KeyspaceName::TimelineIndexes
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteAction {
    Put {
        keyspace: KeyspaceName,
        key: Vec<u8>,
        value: Vec<u8>,
    },
    Delete {
        keyspace: KeyspaceName,
        key: Vec<u8>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteBatchReceipt {
    pub operation_count: usize,
    pub batch_digest: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchReceiptState {
    Present { operation_count: usize },
    Missing,
    Corrupt,
}

impl SourceDatabase {
    pub fn batch_receipt_state_for_digest(&self, digest: &[u8; 32]) -> Result<BatchReceiptState> {
        let key = [b"batch/".as_slice(), digest.as_slice()].concat();
        let snapshot = self.read_snapshot();
        let Some(value) = snapshot.get(KeyspaceName::Batches, &key)? else {
            return Ok(BatchReceiptState::Missing);
        };
        if value.len() != std::mem::size_of::<usize>() {
            return Ok(BatchReceiptState::Corrupt);
        }
        let mut encoded = [0u8; std::mem::size_of::<usize>()];
        encoded.copy_from_slice(&value);
        Ok(BatchReceiptState::Present {
            operation_count: usize::from_be_bytes(encoded),
        })
    }

    pub fn batch_receipt_state(&self, receipt: &WriteBatchReceipt) -> Result<BatchReceiptState> {
        match self.batch_receipt_state_for_digest(&receipt.batch_digest)? {
            BatchReceiptState::Present { operation_count }
                if operation_count == receipt.operation_count =>
            {
                Ok(BatchReceiptState::Present { operation_count })
            }
            BatchReceiptState::Present { .. } => Ok(BatchReceiptState::Corrupt),
            other => Ok(other),
        }
    }
}

fn hash_action(hasher: &mut Sha256, action: &WriteAction) {
    match action {
        WriteAction::Put {
            keyspace,
            key,
            value,
        } => {
            hash_action_bytes(hasher, *keyspace, key, Some(value));
        }
        WriteAction::Delete { keyspace, key } => {
            hash_action_bytes(hasher, *keyspace, key, None);
        }
    }
}

fn hash_action_bytes(
    hasher: &mut Sha256,
    keyspace: KeyspaceName,
    key: &[u8],
    value: Option<&[u8]>,
) {
    hasher.update([u8::from(value.is_none()), keyspace as u8]);
    hasher.update((key.len() as u64).to_be_bytes());
    hasher.update(key);
    if let Some(value) = value {
        hasher.update((value.len() as u64).to_be_bytes());
        hasher.update(value);
    }
}

pub struct SourceReadSnapshot {
    pub(crate) snapshot: read_view::ReadView,
    pub(crate) keyspaces: Arc<HashMap<KeyspaceName, Keyspace>>,
    pub(crate) catalog: Option<Box<SourceReadSnapshot>>,
    immutable_epoch: u64,
    _owner: SourceDatabase,
}

impl SourceReadSnapshot {
    pub(crate) fn require_database(&self, database: &SourceDatabase) -> Result<()> {
        if !Arc::ptr_eq(&self._owner.inner, &database.inner) {
            return Err(FjallStorageError::InvalidEnvelope(
                "read snapshot belongs to another source database".into(),
            ));
        }
        if self.immutable_epoch != database.immutable_epoch() {
            return Err(FjallStorageError::InvalidEnvelope(
                "read snapshot catalog changed after capture".into(),
            ));
        }
        match (&self.catalog, &database.inner.catalog) {
            (Some(snapshot), Some(base)) => snapshot.require_database(base.database()),
            (None, None) => Ok(()),
            _ => Err(FjallStorageError::InvalidEnvelope(
                "read snapshot catalog belongs to another source database".into(),
            )),
        }
    }

    pub fn get(&self, keyspace: KeyspaceName, key: &[u8]) -> Result<Option<Vec<u8>>> {
        if immutable_keyspace(keyspace) {
            if let Some(catalog) = &self.catalog {
                return catalog.get(keyspace, key);
            }
        }
        let value = self
            .snapshot
            .get(
                self.keyspaces
                    .get(&keyspace)
                    .expect("configured keyspace is present"),
                key,
            )
            .map(|value| value.map(|bytes| bytes.to_vec()))
            .map_err(FjallStorageError::from)?;
        if let Some(bytes) = value.as_ref() {
            record_point_read(bytes.len());
        }
        Ok(value)
    }

    pub fn contains_key(&self, keyspace: KeyspaceName, key: &[u8]) -> Result<bool> {
        if immutable_keyspace(keyspace) {
            if let Some(catalog) = &self.catalog {
                return catalog.contains_key(keyspace, key);
            }
        }
        let present = self.snapshot.contains_key(
            self.keyspaces
                .get(&keyspace)
                .expect("configured keyspace is present"),
            key,
        )?;
        if present {
            record_point_read(0);
        }
        Ok(present)
    }

    pub(crate) fn read_view(&self, keyspace: KeyspaceName) -> &read_view::ReadView {
        if immutable_keyspace(keyspace) {
            if let Some(catalog) = &self.catalog {
                return catalog.read_view(keyspace);
            }
        }
        &self.snapshot
    }
}

#[cfg(test)]
#[path = "../tests/unit/database_immutable_seal.rs"]
mod tests;
