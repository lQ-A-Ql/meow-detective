use super::{
    index_key, indexes, merkle, node_key, open_store, record_key, storage_error, Error,
    NativeRecord, Result,
};
use persistence_fjall::{KeyspaceName, PersistMode, SourceStore, WriteAction};
use persistence_sqlite::repositories::lineage_archive::ArchiveSeal;
use std::{path::Path, sync::Arc};

const MAX_BUFFER: usize = 8 * 1024 * 1024;
const MAX_ACTIONS: usize = 4096;
const SYNC_BYTES: usize = 128 * 1024 * 1024;

pub struct ArchiveWriter {
    store: Arc<SourceStore>,
    scope: String,
    manifest: String,
    tree: merkle::Frontier,
    buffer: Buffer,
}

#[derive(Default)]
struct Buffer {
    actions: Vec<WriteAction>,
    bytes: usize,
    unsynced: usize,
    batches: u64,
    syncs: u64,
}

impl Buffer {
    fn put(&mut self, store: &SourceStore, key: Vec<u8>, value: Vec<u8>) -> Result<()> {
        let cost = key.len() + value.len();
        if cost > MAX_BUFFER {
            return Err(Error::Limit("archive record size"));
        }
        if self.bytes + cost > MAX_BUFFER || self.actions.len() >= MAX_ACTIONS {
            self.flush(store)?;
        }
        self.bytes += cost;
        self.actions.push(WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key,
            value,
        });
        Ok(())
    }

    fn flush(&mut self, store: &SourceStore) -> Result<()> {
        if self.actions.is_empty() {
            return Ok(());
        }
        store
            .database()
            .write_batch(&self.actions, PersistMode::Buffer)
            .map_err(storage_error)?;
        self.actions.clear();
        self.batches += 1;
        self.unsynced += std::mem::take(&mut self.bytes);
        Ok(())
    }

    fn sync(&mut self, store: &SourceStore) -> Result<()> {
        self.flush(store)?;
        store
            .database()
            .persist(PersistMode::SyncAll)
            .map_err(storage_error)?;
        self.syncs += 1;
        self.unsynced = 0;
        Ok(())
    }
}

impl ArchiveWriter {
    pub fn begin(root: &Path, manifest: &str) -> Result<Self> {
        super::install_reader();
        let scope = domain::structure::canonical_identity_digest(
            "lineage-archive-attempt-v1",
            &(manifest, uuid::Uuid::new_v4().to_string()),
        )?;
        Ok(Self {
            store: open_store(root, true)?,
            scope,
            manifest: manifest.into(),
            tree: merkle::Frontier::default(),
            buffer: Buffer::default(),
        })
    }

    pub fn append(&mut self, record: &NativeRecord) -> Result<()> {
        let ordinal = self
            .tree
            .count
            .checked_add(1)
            .ok_or(Error::Limit("archive record count"))?;
        let bytes = serde_json::to_vec(record)?;
        let hash = merkle::leaf(&self.manifest, ordinal, &bytes);
        let buffer = &mut self.buffer;
        let store = &self.store;
        let scope = &self.scope;
        buffer.put(store, record_key(scope, ordinal)?, bytes)?;
        for (index, id) in indexes(record)? {
            let key = index_key(scope, index, &id, Some(ordinal))?;
            let value = ordinal.to_be_bytes().to_vec();
            buffer.put(store, key, value)?;
        }
        self.tree.append(hash, |level, position, value| {
            buffer.put(store, node_key(scope, level, position)?, value.to_vec())
        })?;
        Ok(())
    }

    pub fn complete_page(&mut self, page: &str) -> Result<()> {
        if self.buffer.unsynced + self.buffer.bytes >= SYNC_BYTES {
            let root = self.tree.finish(|_, _, _| Ok(()))?;
            let marker = serde_json::to_vec(&(page, self.tree.count, root))?;
            let key = super::encode_key(
                "lineage.sync.v1",
                &[
                    super::KeyPart::Text(self.scope.clone()),
                    super::KeyPart::U64(self.tree.count),
                ],
            )
            .map_err(storage_error)?;
            self.buffer.put(&self.store, key, marker)?;
            self.buffer.sync(&self.store)?;
        }
        Ok(())
    }

    pub fn seal(
        mut self,
        receipt: &domain::evidence_lineage::ReceiptRef,
        kind: &str,
        prior_sequence: u64,
    ) -> Result<ArchiveSeal> {
        let source = receipt.generation().source_revision();
        let root = self.tree.finish(|level, position, value| {
            self.buffer.put(
                &self.store,
                node_key(&self.scope, level, position)?,
                value.to_vec(),
            )
        })?;
        self.buffer.flush(&self.store)?;
        let index_digest =
            super::scan::index_digest(&self.store.database().read_snapshot(), &self.scope)?;
        let seal = ArchiveSeal {
            manifest: self.manifest,
            root: hex::encode(root),
            index_digest,
            receipt_id: receipt.id().into(),
            count: self.tree.count,
            source_id: source.source_id.clone(),
            revision: source.revision,
            kind: kind.into(),
            prior_sequence,
            storage_key: self.scope,
        };
        self.buffer.put(
            &self.store,
            record_key(&seal.storage_key, 0)?,
            serde_json::to_vec(&seal)?,
        )?;
        self.buffer.sync(&self.store)?;
        tracing::trace!(target:"meow_import_postprocess",stage="lineageArchiveSeal",
            facts=seal.count,batches=self.buffer.batches,syncs=self.buffer.syncs,
            "sealed native records");
        Ok(seal)
    }
}
