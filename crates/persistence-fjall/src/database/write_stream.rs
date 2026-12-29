use super::read_view::SharedTransaction;
use super::*;
use fjall::Readable;

type WriteAdmission = Box<dyn FnMut(usize) -> std::io::Result<()>>;

pub(crate) struct WriteStream<'a> {
    transaction: SharedTransaction,
    keyspaces: &'a HashMap<KeyspaceName, Keyspace>,
    hasher: Option<Sha256>,
    operation_count: usize,
    action_bytes: usize,
    mode: PersistMode,
    immutable_epoch: &'a AtomicU64,
    immutable_changed: bool,
    immutable_sealed: &'a AtomicBool,
    analysis_epoch: &'a AtomicU64,
    analysis_changed: bool,
    meta_mutation_epoch: &'a AtomicU64,
    meta_changed: bool,
    reserve: Option<WriteAdmission>,
}

impl<'a> WriteStream<'a> {
    pub(super) fn new(
        transaction: SharedTransaction,
        state: &'a DatabaseState,
        mode: PersistMode,
    ) -> Self {
        Self {
            transaction,
            keyspaces: &state.keyspaces,
            hasher: Some(Sha256::new()),
            operation_count: 0,
            action_bytes: 0,
            mode,
            immutable_epoch: &state.immutable_epoch,
            immutable_changed: false,
            immutable_sealed: &state.immutable_sealed,
            analysis_epoch: &state.analysis_epoch,
            analysis_changed: false,
            meta_mutation_epoch: &state.meta_mutation_epoch,
            meta_changed: false,
            reserve: None,
        }
    }

    pub(crate) fn set_admission(
        &mut self,
        reserve: impl FnMut(usize) -> std::io::Result<()> + 'static,
    ) {
        self.reserve = Some(Box::new(reserve));
    }

    fn admit(&mut self, key: usize, value: usize) -> Result<()> {
        if let Some(reserve) = &mut self.reserve {
            // Retained payload, native memtable/index and commit-batch overhead.
            // Charge before handing bytes to the transaction; the permit
            // owner stays here through commit or rollback.
            reserve(
                key.saturating_add(value)
                    .saturating_mul(2)
                    .saturating_add(256),
            )?;
        }
        Ok(())
    }

    pub(crate) fn put(
        &mut self,
        keyspace: KeyspaceName,
        key: Vec<u8>,
        value: Vec<u8>,
    ) -> Result<()> {
        self.admit(key.capacity(), value.capacity())?;
        self.immutable_changed |= immutable_keyspace(keyspace);
        self.analysis_changed |= analysis_keyspace(keyspace);
        self.meta_changed |= keyspace == KeyspaceName::Meta;
        self.action_bytes += key.len() + value.len();
        hash_action_bytes(
            self.hasher
                .as_mut()
                .expect("streamed write digest is available"),
            keyspace,
            &key,
            Some(&value),
        );
        let keyspace = self
            .keyspaces
            .get(&keyspace)
            .expect("configured keyspace is present");
        self.transaction
            .lock()
            .expect("transaction lock is valid")
            .as_mut()
            .expect("transaction is active")
            .insert(keyspace, key, value);
        self.operation_count += 1;
        Ok(())
    }

    pub(crate) fn delete(&mut self, keyspace: KeyspaceName, key: Vec<u8>) -> Result<()> {
        self.admit(key.capacity(), 0)?;
        self.immutable_changed |= immutable_keyspace(keyspace);
        self.analysis_changed |= analysis_keyspace(keyspace);
        self.meta_changed |= keyspace == KeyspaceName::Meta;
        self.action_bytes += key.len();
        hash_action_bytes(
            self.hasher
                .as_mut()
                .expect("streamed write digest is available"),
            keyspace,
            &key,
            None,
        );
        let keyspace = self
            .keyspaces
            .get(&keyspace)
            .expect("configured keyspace is present");
        self.transaction
            .lock()
            .expect("transaction lock is valid")
            .as_mut()
            .expect("transaction is active")
            .remove(keyspace, key);
        self.operation_count += 1;
        Ok(())
    }

    pub(crate) fn apply(&mut self, action: WriteAction) -> Result<()> {
        match action {
            WriteAction::Put {
                keyspace,
                key,
                value,
            } => self.put(keyspace, key, value),
            WriteAction::Delete { keyspace, key } => self.delete(keyspace, key),
        }
    }

    pub(crate) fn get(&self, keyspace: KeyspaceName, key: &[u8]) -> Result<Option<Vec<u8>>> {
        let value = self
            .transaction
            .lock()
            .map_err(|_| FjallStorageError::LockPoisoned)?
            .as_ref()
            .expect("transaction is active")
            .get(self.keyspace(keyspace), key)
            .map(|value| value.map(|bytes| bytes.to_vec()))
            .map_err(FjallStorageError::from)?;
        if let Some(bytes) = &value {
            record_point_read(bytes.len());
        }
        Ok(value)
    }

    fn keyspace(&self, name: KeyspaceName) -> &Keyspace {
        self.keyspaces
            .get(&name)
            .expect("configured keyspace is present")
    }

    pub(super) fn finish(mut self) -> Result<WriteBatchReceipt> {
        if self.immutable_changed && self.immutable_sealed.load(Ordering::Acquire) {
            return Err(FjallStorageError::InvalidEnvelope(
                "verified generation is immutable".into(),
            ));
        }
        let digest: [u8; 32] = self
            .hasher
            .take()
            .expect("streamed write digest is available")
            .finalize()
            .into();
        if self.operation_count > 0 {
            self.admit(b"batch/".len() + digest.len(), std::mem::size_of::<u64>())?;
        }
        let mut transaction = self
            .transaction
            .lock()
            .map_err(|_| FjallStorageError::LockPoisoned)?
            .take()
            .expect("transaction is active");
        if self.operation_count > 0 {
            transaction.insert(
                self.keyspaces
                    .get(&KeyspaceName::Batches)
                    .expect("configured keyspace is present"),
                [b"batch/".as_slice(), digest.as_slice()].concat(),
                self.operation_count.to_be_bytes().to_vec(),
            );
        }
        let operation_count = self.operation_count;
        transaction
            .commit()?
            .map_err(|_| FjallStorageError::WriteConflict)?;
        if self.immutable_changed {
            self.immutable_epoch.fetch_add(1, Ordering::Release);
        }
        if self.analysis_changed {
            self.analysis_epoch.fetch_add(1, Ordering::Release);
        }
        if self.meta_changed {
            self.meta_mutation_epoch.fetch_add(1, Ordering::Release);
        }
        if operation_count > 0 {
            record_write_batch(
                operation_count,
                self.action_bytes,
                matches!(self.mode, PersistMode::SyncAll),
            );
        }
        Ok(WriteBatchReceipt {
            operation_count,
            batch_digest: digest,
        })
    }
}
