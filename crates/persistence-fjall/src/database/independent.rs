use super::*;

impl SourceDatabase {
    pub fn write_batch_independent(
        &self,
        actions: &[WriteAction],
        mode: PersistMode,
    ) -> Result<WriteBatchReceipt> {
        let _permit = self
            .inner
            .lifecycle
            .read()
            .map_err(|_| FjallStorageError::LockPoisoned)?;
        self.ensure_regular_write()?;
        let immutable = actions.iter().any(|action| {
            let (WriteAction::Put { keyspace, .. } | WriteAction::Delete { keyspace, .. }) = action;
            immutable_keyspace(*keyspace)
        });
        if immutable {
            return Err(FjallStorageError::InvalidEnvelope(
                "independent batches cannot modify the evidence catalog".into(),
            ));
        }
        let mut batch = self.inner.engine.batch().durability(Some(mode.into()));
        let mut digest = Sha256::new();
        let mut bytes = 0;
        let mut analysis = false;
        for action in actions {
            hash_action(&mut digest, action);
            match action {
                WriteAction::Put {
                    keyspace,
                    key,
                    value,
                } => {
                    analysis |= analysis_keyspace(*keyspace);
                    bytes += key.len() + value.len();
                    batch.insert(&self.inner.keyspaces[keyspace], key.clone(), value.clone());
                }
                WriteAction::Delete { keyspace, key } => {
                    analysis |= analysis_keyspace(*keyspace);
                    bytes += key.len();
                    batch.remove(&self.inner.keyspaces[keyspace], key.clone());
                }
            }
        }
        let batch_digest: [u8; 32] = digest.finalize().into();
        if !actions.is_empty() {
            batch.insert(
                &self.inner.keyspaces[&KeyspaceName::Batches],
                [b"batch/".as_slice(), batch_digest.as_slice()].concat(),
                actions.len().to_be_bytes().to_vec(),
            );
        }
        batch.commit()?;
        if analysis {
            self.inner.analysis_epoch.fetch_add(1, Ordering::Release);
        }
        if !actions.is_empty() {
            record_write_batch(actions.len(), bytes, matches!(mode, PersistMode::SyncAll));
        }
        Ok(WriteBatchReceipt {
            operation_count: actions.len(),
            batch_digest,
        })
    }
}
