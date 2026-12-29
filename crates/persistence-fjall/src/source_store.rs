use crate::{
    codec::VersionedEnvelope,
    database::{
        DatabaseConfig, PersistMode, SourceDatabase, SourceReadSnapshot, WriteAction,
        WriteBatchReceipt,
    },
    errors::Result,
    keyspaces::KeyspaceName,
};
use std::{path::Path, sync::Arc};

mod analysis_fence;
mod clone;
mod shared;
pub use clone::SourceCloneProgress;
pub(crate) use clone::{ensure_not_cancelled, read_bounded_page};
pub(crate) use shared::register_existing;
pub use shared::{
    canonicalize_or_resolve, close_shared_source_stores_under, open_shared_source_store,
    SharedSourceStoreCloseGuard,
};

#[derive(Clone)]
pub struct SourceStore {
    database: SourceDatabase,
}
impl SourceStore {
    pub fn open(path: impl AsRef<Path>, config: DatabaseConfig) -> Result<Self> {
        Ok(Self {
            database: SourceDatabase::open(path, config)?,
        })
    }
    pub fn database(&self) -> &SourceDatabase {
        &self.database
    }

    pub fn is_exclusively_owned(&self) -> bool {
        Arc::strong_count(&self.database.inner) == 1
    }

    /// The live, verified base held by a generation that shares its catalog.
    pub fn referenced_catalog(&self) -> Option<Arc<Self>> {
        self.database.inner.catalog.clone()
    }

    pub fn write_envelope(
        &self,
        keyspace: KeyspaceName,
        key: Vec<u8>,
        envelope: &VersionedEnvelope,
        mode: PersistMode,
    ) -> Result<WriteBatchReceipt> {
        self.database.write_batch(
            &[WriteAction::Put {
                keyspace,
                key,
                value: envelope.encode()?,
            }],
            mode,
        )
    }
    pub fn read_envelope(
        &self,
        snapshot: &SourceReadSnapshot,
        keyspace: KeyspaceName,
        key: &[u8],
    ) -> Result<Option<VersionedEnvelope>> {
        snapshot
            .get(keyspace, key)?
            .map(|value| VersionedEnvelope::decode(&value))
            .transpose()
    }

    pub fn read_raw(
        &self,
        snapshot: &SourceReadSnapshot,
        keyspace: KeyspaceName,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>> {
        snapshot.get(keyspace, key)
    }

    pub fn write_immutable_envelopes(
        &self,
        keyspace: KeyspaceName,
        entries: &[(Vec<u8>, VersionedEnvelope)],
        mode: PersistMode,
    ) -> Result<WriteBatchReceipt> {
        let encoded = entries
            .iter()
            .map(|(key, envelope)| Ok((key, envelope.encode()?)))
            .collect::<Result<Vec<_>>>()?;
        self.database.write_transaction(mode, |snapshot| {
            let mut actions = Vec::new();
            for (key, value) in &encoded {
                match snapshot.get(keyspace, key)? {
                    Some(prior) if prior != *value => {
                        return Err(crate::FjallStorageError::ImmutableRecordConflict);
                    }
                    Some(_) => {}
                    None => actions.push(WriteAction::Put {
                        keyspace,
                        key: (*key).clone(),
                        value: value.clone(),
                    }),
                }
            }
            if !actions.is_empty() && actions.len() != entries.len() {
                return Err(crate::FjallStorageError::ImmutableRecordConflict);
            }
            Ok(actions)
        })
    }

    pub fn write_raw(
        &self,
        keyspace: KeyspaceName,
        key: Vec<u8>,
        value: Vec<u8>,
        mode: PersistMode,
    ) -> Result<WriteBatchReceipt> {
        self.database.write_batch(
            &[WriteAction::Put {
                keyspace,
                key,
                value,
            }],
            mode,
        )
    }
}
