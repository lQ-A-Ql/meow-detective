use self::lookup::PendingLookups;
use super::preparation::Prepared;
use super::{
    index_key, indexes, merkle, node_key, open_store, record_key, storage_error, Error, Index,
    NativeRecord, Result,
};
use persistence_fjall::{KeyspaceName, PersistMode, SourceStore, WriteAction};
use persistence_sqlite::repositories::lineage_archive::ArchiveSeal;
use std::{path::Path, sync::Arc};

mod lookup;

const MAX_BUFFER: usize = 8 * 1024 * 1024;
const MAX_ACTIONS: usize = 4096;
const SYNC_BYTES: usize = 128 * 1024 * 1024;

pub struct ArchiveWriter {
    store: Arc<SourceStore>,
    scope: String,
    manifest: String,
    prior_sequence: u64,
    prepared: Option<Prepared>,
    lookups: PendingLookups,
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
    pub fn begin(
        root: &Path,
        manifest: &str,
        prior_sequence: u64,
        receipt: &domain::evidence_lineage::ReceiptRef,
        kind: &str,
        count: u64,
    ) -> Result<Self> {
        super::install_reader();
        let store = open_store(root, true)?;
        let prepared =
            super::preparation::find(&store, manifest, prior_sequence, receipt, kind, count)?;
        let scope = match &prepared {
            Some(prepared) => prepared.seal.storage_key.clone(),
            None => fresh_scope(manifest)?,
        };
        Ok(Self {
            store,
            scope,
            manifest: manifest.into(),
            prior_sequence,
            prepared,
            lookups: PendingLookups::default(),
            tree: merkle::Frontier::default(),
            buffer: Buffer::default(),
        })
    }

    pub fn append(
        &mut self,
        mut record: NativeRecord,
        mut history: impl FnMut(Index, &str) -> Result<Option<NativeRecord>>,
    ) -> Result<()> {
        let identity = record.version.identity();
        record.previous = self
            .lookup_or_history(Index::Head, identity.logical_key(), &mut history)?
            .map(|record| record.version.identity().clone());
        let prior = self.lookup_or_history(Index::Version, identity.version_id(), &mut history)?;
        if prior
            .as_ref()
            .is_some_and(|r| r.version != record.version || r.relation != record.relation)
        {
            return Err(Error::Conflict("archive version content or relation"));
        }
        record.first_publication = prior.is_none();

        let ordinal = self
            .tree
            .count
            .checked_add(1)
            .ok_or(Error::Limit("archive record count"))?;
        let bytes = serde_json::to_vec(&record)?;
        if let Some(prepared) = &self.prepared {
            let expected = prepared
                .snapshot
                .get(KeyspaceName::Meta, &record_key(&self.scope, ordinal)?)
                .map_err(storage_error)?;
            if expected.as_ref() == Some(&bytes) {
                self.tree.count = ordinal;
                return Ok(());
            }
            self.rebuild_verified_prefix()?;
        }
        self.write_record(&record, ordinal, bytes)
    }

    fn write_record(&mut self, record: &NativeRecord, ordinal: u64, bytes: Vec<u8>) -> Result<()> {
        let hash = merkle::leaf(&self.manifest, ordinal, &bytes);
        let buffer = &mut self.buffer;
        let store = &self.store;
        let scope = &self.scope;
        buffer.put(store, record_key(scope, ordinal)?, bytes)?;
        let slot = (buffer.batches, buffer.actions.len() - 1);
        for (index, id) in indexes(record)? {
            let key = index_key(scope, index, &id, Some(ordinal))?;
            let value = ordinal.to_be_bytes().to_vec();
            buffer.put(store, key, value)?;
        }
        self.tree.append(hash, |level, position, value| {
            buffer.put(store, node_key(scope, level, position)?, value.to_vec())
        })?;
        self.lookups.record(record, ordinal, slot, buffer.batches);
        Ok(())
    }

    fn rebuild_verified_prefix(&mut self) -> Result<()> {
        let prepared = self.prepared.take().expect("replaying a prepared archive");
        let verified = std::mem::take(&mut self.tree).count;
        self.scope = fresh_scope(&self.manifest)?;
        for ordinal in 1..=verified {
            let bytes = prepared
                .snapshot
                .get(
                    KeyspaceName::Meta,
                    &record_key(&prepared.seal.storage_key, ordinal)?,
                )
                .map_err(storage_error)?
                .ok_or(Error::NotFound("verified prepared record"))?;
            let record = serde_json::from_slice(&bytes)?;
            self.write_record(&record, ordinal, bytes)?;
        }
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
    ) -> Result<ArchiveSeal> {
        let source = receipt.generation().source_revision();
        if let Some(prepared) = self.prepared.take() {
            if prepared.seal.count != self.tree.count {
                return Err(Error::Binding("archive replay count"));
            }
            self.buffer.sync(&self.store)?;
            return Ok(prepared.seal);
        }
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
            prior_sequence: self.prior_sequence,
            storage_key: self.scope,
        };
        let encoded = serde_json::to_vec(&seal)?;
        self.buffer.put(
            &self.store,
            record_key(&seal.storage_key, 0)?,
            encoded.clone(),
        )?;
        self.buffer.put(
            &self.store,
            super::preparation::key(&seal.manifest, seal.prior_sequence)?,
            encoded,
        )?;
        self.buffer.sync(&self.store)?;
        tracing::trace!(target:"meow_import_postprocess",stage="lineageArchiveSeal",
            facts=seal.count,batches=self.buffer.batches,syncs=self.buffer.syncs,
            "sealed native records");
        Ok(seal)
    }
}

fn fresh_scope(manifest: &str) -> Result<String> {
    Ok(domain::structure::canonical_identity_digest(
        "lineage-archive-attempt-v1",
        &(manifest, uuid::Uuid::new_v4().to_string()),
    )?)
}
