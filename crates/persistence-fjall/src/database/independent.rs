use super::*;

impl SourceDatabase {
    pub fn write_batch_independent(
        &self,
        actions: &[WriteAction],
        mode: PersistMode,
    ) -> Result<WriteBatchReceipt> {
        self.commit_independent_batch(mode, actions.len(), actions.iter().cloned(), true)
    }

    /// Move buffered actions into an atomic write-only batch sharing conflict tracking.
    /// Rejects immutable keyspaces before draining `actions`.
    pub fn drain_write_batch_independent(
        &self,
        actions: &mut Vec<WriteAction>,
        mode: PersistMode,
    ) -> Result<WriteBatchReceipt> {
        if actions.iter().any(is_immutable_action) {
            return Err(FjallStorageError::InvalidEnvelope(
                "independent batches cannot modify the evidence catalog".into(),
            ));
        }
        let count = actions.len();
        self.commit_independent_batch(mode, count, actions.drain(..), true)
    }

    /// Commit strictly validated append-only `Put` actions in `KeyspaceName::Meta`
    /// without bumping `meta_mutation_epoch`.
    pub fn drain_append_only_meta_batch(
        &self,
        actions: &mut Vec<WriteAction>,
        mode: PersistMode,
        is_allowed_key: impl Fn(&[u8]) -> bool,
    ) -> Result<WriteBatchReceipt> {
        if actions.iter().any(|action| {
            !matches!(
                action,
                WriteAction::Put {
                    keyspace: KeyspaceName::Meta,
                    key,
                    ..
                } if is_allowed_key(key)
            )
        }) {
            return Err(FjallStorageError::InvalidEnvelope(
                "append-only meta batch requires allowed Put actions in Meta".into(),
            ));
        }
        let count = actions.len();
        self.commit_independent_batch(mode, count, actions.drain(..), false)
    }

    fn commit_independent_batch(
        &self,
        mode: PersistMode,
        count: usize,
        actions: impl IntoIterator<Item = WriteAction>,
        bump_meta_epoch: bool,
    ) -> Result<WriteBatchReceipt> {
        let _permit = self
            .inner
            .lifecycle
            .read()
            .map_err(|_| FjallStorageError::LockPoisoned)?;
        self.ensure_regular_write()?;
        let mut batch = self
            .inner
            .engine
            .batch_with_capacity(count.saturating_add(usize::from(count > 0)))
            .durability(Some(mode.into()));
        let mut digest = Sha256::new();
        let mut bytes = 0;
        let mut operation_count = 0usize;
        let mut analysis = false;
        let mut meta = false;
        for action in actions {
            if is_immutable_action(&action) {
                return Err(FjallStorageError::InvalidEnvelope(
                    "independent batches cannot modify the evidence catalog".into(),
                ));
            }
            hash_action(&mut digest, &action);
            operation_count += 1;
            match action {
                WriteAction::Put {
                    keyspace,
                    key,
                    value,
                } => {
                    analysis |= analysis_keyspace(keyspace);
                    meta |= keyspace == KeyspaceName::Meta;
                    bytes += key.len() + value.len();
                    batch.insert(&self.inner.keyspaces[&keyspace], key, value);
                }
                WriteAction::Delete { keyspace, key } => {
                    analysis |= analysis_keyspace(keyspace);
                    meta |= keyspace == KeyspaceName::Meta;
                    bytes += key.len();
                    batch.remove(&self.inner.keyspaces[&keyspace], key);
                }
            }
        }
        let batch_digest: [u8; 32] = digest.finalize().into();
        if operation_count > 0 {
            batch.insert(
                &self.inner.keyspaces[&KeyspaceName::Batches],
                [b"batch/".as_slice(), batch_digest.as_slice()].concat(),
                operation_count.to_be_bytes().to_vec(),
            );
        }
        batch.commit()?;
        if analysis {
            self.inner.analysis_epoch.fetch_add(1, Ordering::Release);
        }
        if bump_meta_epoch && meta {
            self.inner
                .meta_mutation_epoch
                .fetch_add(1, Ordering::Release);
        }
        if operation_count > 0 {
            record_write_batch(operation_count, bytes, matches!(mode, PersistMode::SyncAll));
        }
        Ok(WriteBatchReceipt {
            operation_count,
            batch_digest,
        })
    }
}

fn is_immutable_action(action: &WriteAction) -> bool {
    let (WriteAction::Put { keyspace, .. } | WriteAction::Delete { keyspace, .. }) = action;
    immutable_keyspace(*keyspace)
}
