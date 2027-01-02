use self::lookup::PendingLookups;
use super::preparation::Prepared;
use super::{
    merkle, open_store, record_key, storage_error, visit_indexes, Error, Index, NativeRecord,
    Result,
};
use persistence_fjall::{KeyspaceName, PersistMode, SourceStore, WriteAction};
use persistence_sqlite::repositories::ArchiveSeal;
use std::{path::Path, sync::Arc, time::Instant};

mod batch;
mod keys;
pub(in crate::lineage_archive) use self::keys::ScopeKeyEncoder;
mod lookup;
mod progress;

const MAX_BUFFER: usize = 16 * 1024 * 1024;
const MAX_ACTIONS: usize = 65_536;
const SYNC_BYTES: usize = 128 * 1024 * 1024;

pub struct ArchiveWriter {
    store: Arc<SourceStore>,
    scope: String,
    keys: ScopeKeyEncoder,
    manifest: String,
    prior_sequence: u64,
    receipt: domain::evidence_lineage::ReceiptRef,
    kind: String,
    prepared: Option<Prepared>,
    sealing: Option<progress::Sealing>,
    lookups: PendingLookups,
    sealed_targets: Option<super::reader::verification::demand::TargetDemand>,
    tree: merkle::Frontier,
    buffer: Buffer,
    lookup_ns: u128,
    encode_ns: u128,
    write_record_ns: u128,
}

struct Buffer {
    actions: Vec<WriteAction>,
    bytes: usize,
    unsynced: usize,
    batches: u64,
    syncs: u64,
    profile: bool,
    actions_written: u64,
    action_limit_flushes: u64,
    byte_limit_flushes: u64,
    flush_ns: u128,
    max_flush_ns: u128,
    sync_ns: u128,
    max_sync_ns: u128,
    scope: String,
    prepared_key: Vec<u8>,
    scope_is_fresh: bool,
}

impl Buffer {
    fn new(scope: String, prepared_key: Vec<u8>, scope_is_fresh: bool, profile: bool) -> Self {
        Self {
            actions: Vec::new(),
            bytes: 0,
            unsynced: 0,
            batches: 0,
            syncs: 0,
            profile,
            actions_written: 0,
            action_limit_flushes: 0,
            byte_limit_flushes: 0,
            flush_ns: 0,
            max_flush_ns: 0,
            sync_ns: 0,
            max_sync_ns: 0,
            scope,
            prepared_key,
            scope_is_fresh,
        }
    }

    fn set_fresh_scope(&mut self, scope: &str) -> Result<()> {
        if !self.actions.is_empty() {
            return Err(Error::Conflict("archive buffer not empty"));
        }
        self.scope = scope.to_owned();
        self.scope_is_fresh = true;
        Ok(())
    }

    fn put(&mut self, store: &SourceStore, key: Vec<u8>, value: Vec<u8>) -> Result<()> {
        let cost = key.len() + value.len();
        if cost > MAX_BUFFER {
            return Err(Error::Limit("archive record size"));
        }
        let action_limit = self.actions.len() >= MAX_ACTIONS;
        let byte_limit =
            self.bytes + cost + (self.actions.len() + 1) * std::mem::size_of::<WriteAction>()
                > MAX_BUFFER;
        if !self.actions.is_empty() && (action_limit || byte_limit) {
            self.action_limit_flushes += u64::from(action_limit && !byte_limit);
            self.byte_limit_flushes += u64::from(byte_limit);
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
        let started = self.profile.then(Instant::now);
        let receipt = if self.scope_is_fresh {
            store
                .database()
                .drain_append_only_meta_batch(&mut self.actions, PersistMode::Buffer, |key| {
                    is_scoped_or_prepared_key(key, &self.scope, &self.prepared_key)
                })
                .map_err(storage_error)?
        } else {
            store
                .database()
                .drain_write_batch_independent(&mut self.actions, PersistMode::Buffer)
                .map_err(storage_error)?
        };
        if let Some(started) = started {
            let elapsed = started.elapsed().as_nanos();
            self.flush_ns += elapsed;
            self.max_flush_ns = self.max_flush_ns.max(elapsed);
        }
        self.actions_written += receipt.operation_count as u64;
        self.batches += 1;
        self.unsynced += std::mem::take(&mut self.bytes);
        Ok(())
    }

    fn sync(&mut self, store: &SourceStore) -> Result<()> {
        self.flush(store)?;
        let started = self.profile.then(Instant::now);
        store
            .database()
            .persist(PersistMode::SyncAll)
            .map_err(storage_error)?;
        if let Some(started) = started {
            let elapsed = started.elapsed().as_nanos();
            self.sync_ns += elapsed;
            self.max_sync_ns = self.max_sync_ns.max(elapsed);
        }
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
        let prepared_key = super::preparation::key(manifest, prior_sequence)?;
        let (scope, scope_is_fresh) = match &prepared {
            Some(prepared) => (prepared.seal.storage_key.clone(), false),
            None => {
                let scope = fresh_scope(manifest)?;
                require_fresh_scope(&store, &scope)?;
                (scope, true)
            }
        };
        let lookups = if prepared.is_some() {
            PendingLookups::default()
        } else {
            PendingLookups::for_records(count)
        };
        let keys = ScopeKeyEncoder::new(&scope)?;
        let profile = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
        let sealed_targets = (prepared.is_none() && kind == "native-processing")
            .then(|| super::reader::verification::demand::TargetDemand::for_writer(receipt));
        Ok(Self {
            store,
            scope: scope.clone(),
            keys,
            manifest: manifest.into(),
            prior_sequence,
            receipt: receipt.clone(),
            kind: kind.into(),
            prepared,
            sealing: None,
            lookups,
            sealed_targets,
            tree: merkle::Frontier::default(),
            buffer: Buffer::new(scope, prepared_key, scope_is_fresh, profile),
            lookup_ns: 0,
            encode_ns: 0,
            write_record_ns: 0,
        })
    }

    pub fn append_with_assertion_history(
        &mut self,
        mut record: NativeRecord,
        mut history: impl FnMut(
            Index,
            &str,
        )
            -> Result<Option<persistence_sqlite::repositories::HistoricalAssertion>>,
    ) -> Result<()> {
        use persistence_sqlite::repositories::HistoricalAssertion;
        if self.sealing.is_some() {
            return Err(Error::Conflict("archive already sealing"));
        }
        if record.execution.verification().receipt() != &self.receipt {
            return Err(Error::Conflict("archive execution receipt"));
        }
        if self.prepared.as_ref().is_some_and(|p| !p.verified()) {
            self.advance_recovery(&std::sync::atomic::AtomicBool::new(false), None)?;
        }
        let lookup_started = self.buffer.profile.then(Instant::now);
        let identity = record.version.identity();
        let mut lookup = |index: Index, key: &str| -> Result<Option<HistoricalAssertion>> {
            if let Some(existing) = self.lookup(index, key)? {
                if existing.version.identity().version_id() == identity.version_id()
                    && (existing.version != record.version || existing.relation != record.relation)
                {
                    return Err(Error::Conflict("archive version content or relation"));
                }
                return Ok(Some(HistoricalAssertion {
                    identity: existing.version.identity().clone(),
                    content_sha256: existing.version.content_sha256().to_owned(),
                    relation: existing.relation,
                }));
            }
            history(index, key)
        };
        let head = lookup(Index::Head, identity.logical_key())?;
        record.previous = head.as_ref().map(|entry| entry.identity.clone());
        let prior = if head
            .as_ref()
            .is_some_and(|entry| entry.identity.version_id() == identity.version_id())
        {
            head
        } else {
            lookup(Index::Version, identity.version_id())?
        };
        if prior.as_ref().is_some_and(|entry| {
            entry.identity != *identity
                || entry.content_sha256 != record.version.content_sha256()
                || entry.relation != record.relation
        }) {
            return Err(Error::Conflict("archive version content or relation"));
        }
        record.first_publication = prior.is_none();
        if let Some(started) = lookup_started {
            self.lookup_ns += started.elapsed().as_nanos();
        }
        self.finish_append(record)
    }

    fn finish_append(&mut self, record: NativeRecord) -> Result<()> {
        let ordinal = self
            .tree
            .count
            .checked_add(1)
            .ok_or(Error::Limit("archive record count"))?;
        let encode_started = self.buffer.profile.then(Instant::now);
        let bytes = serde_json::to_vec(&record)?;
        if let Some(started) = encode_started {
            self.encode_ns += started.elapsed().as_nanos();
        }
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
        let started = self.buffer.profile.then(Instant::now);
        let before_flush = self.buffer.flush_ns;
        let hash = merkle::leaf(&self.manifest, ordinal, &bytes);
        let buffer = &mut self.buffer;
        let store = &self.store;
        let keys = &self.keys;
        buffer.put(store, keys.record_key(ordinal), bytes)?;
        let slot = (buffer.batches, buffer.actions.len() - 1);
        let ordinal_bytes = ordinal.to_be_bytes();
        visit_indexes(record, |index, id| {
            let key = keys.index_key(index, id, ordinal)?;
            buffer.put(store, key, ordinal_bytes.to_vec())
        })?;
        self.tree.append(hash, |level, position, value| {
            buffer.put(store, keys.node_key(level, position), value.to_vec())
        })?;
        self.lookups.record(record, ordinal, slot, buffer.batches);
        if let Some(targets) = &mut self.sealed_targets {
            if !targets.push_native(record) || targets.overflowed() {
                self.sealed_targets = None;
            }
        }
        if let Some(started) = started {
            self.write_record_ns += started
                .elapsed()
                .as_nanos()
                .saturating_sub(buffer.flush_ns - before_flush);
        }
        Ok(())
    }

    fn rebuild_verified_prefix(&mut self) -> Result<()> {
        let prepared = self.prepared.take().expect("replaying a prepared archive");
        self.sealed_targets = None;
        let verified = std::mem::take(&mut self.tree).count;
        self.scope = fresh_scope(&self.manifest)?;
        require_fresh_scope(&self.store, &self.scope)?;
        self.keys = ScopeKeyEncoder::new(&self.scope)?;
        self.buffer.set_fresh_scope(&self.scope)?;
        self.lookups = PendingLookups::for_records(prepared.seal.count);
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

    pub fn complete_page(&mut self) -> Result<()> {
        if self.buffer.unsynced + self.buffer.bytes >= SYNC_BYTES {
            self.buffer.sync(&self.store)?;
        }
        Ok(())
    }

    pub fn seal(
        self,
        receipt: &domain::evidence_lineage::ReceiptRef,
        kind: &str,
    ) -> Result<ArchiveSeal> {
        Ok(self.finish_seal(receipt, kind)?.0)
    }

    pub fn seal_for_publication(
        self,
        receipt: &domain::evidence_lineage::ReceiptRef,
        kind: &str,
        reader: &dyn persistence_sqlite::repositories::ArchiveRead,
    ) -> Result<ArchiveSeal> {
        let store = Arc::clone(&self.store);
        let (seal, epoch, filter, targets) = self.finish_seal(receipt, kind)?;
        super::reader::remember_sealed_index(reader, &store, epoch, &seal, filter, targets)?;
        Ok(seal)
    }

    #[allow(clippy::type_complexity)]
    fn finish_seal(
        mut self,
        receipt: &domain::evidence_lineage::ReceiptRef,
        kind: &str,
    ) -> Result<(
        ArchiveSeal,
        u64,
        Option<std::rc::Rc<super::history::HistoryKeys>>,
        Option<super::reader::verification::demand::TargetDemand>,
    )> {
        if receipt != &self.receipt || kind != self.kind {
            return Err(Error::Binding("archive seal identity"));
        }
        let source = receipt.generation().source_revision();
        if let Some(prepared) = self.prepared.take() {
            if !prepared.verified() || prepared.seal.count != self.tree.count {
                return Err(Error::Binding("archive replay count"));
            }
            self.buffer.sync(&self.store)?;
            return Ok((prepared.seal, prepared.epoch, None, None));
        }
        self.advance_seal(&std::sync::atomic::AtomicBool::new(false), None)?;
        let (root, index_digest, epoch, filter) = self
            .sealing
            .take()
            .ok_or(Error::Binding("archive sealing progress"))?
            .finish()?;
        let targets = self
            .sealed_targets
            .take()
            .filter(|t| !t.overflowed() && t.count == self.tree.count);
        let seal = ArchiveSeal {
            manifest: self.manifest,
            root,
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
        self.buffer
            .put(&self.store, self.keys.record_key(0), encoded.clone())?;
        self.buffer.put(
            &self.store,
            super::preparation::key(&seal.manifest, seal.prior_sequence)?,
            encoded,
        )?;
        self.buffer.sync(&self.store)?;
        tracing::trace!(target:"meow_import_postprocess",stage="lineageArchiveSeal",
            facts=seal.count,batches=self.buffer.batches,syncs=self.buffer.syncs,
            actions=self.buffer.actions_written,
            action_limit_flushes=self.buffer.action_limit_flushes,
            byte_limit_flushes=self.buffer.byte_limit_flushes,
            lookup_ns=self.lookup_ns as u64, encode_ns=self.encode_ns as u64,
            record_and_index_ns=self.write_record_ns as u64,
            flush_ns=self.buffer.flush_ns as u64, max_flush_ns=self.buffer.max_flush_ns as u64,
            sync_ns=self.buffer.sync_ns as u64, max_sync_ns=self.buffer.max_sync_ns as u64,
            "sealed native records");
        Ok((seal, epoch, filter, targets))
    }
}

fn fresh_scope(manifest: &str) -> Result<String> {
    Ok(domain::structure::canonical_blake3(
        "lineage-archive-attempt-v1",
        &(manifest, uuid::Uuid::new_v4().to_string()),
    )?)
}

fn require_fresh_scope(store: &SourceStore, scope: &str) -> Result<()> {
    if store
        .database()
        .read_snapshot()
        .contains_key(KeyspaceName::Meta, &record_key(scope, 0)?)
        .map_err(storage_error)?
    {
        return Err(Error::Conflict("archive scope collision"));
    }
    Ok(())
}

fn is_scoped_or_prepared_key(key: &[u8], scope: &str, prepared_key: &[u8]) -> bool {
    if key == prepared_key {
        return true;
    }
    let Some((&version, rest)) = key.split_first() else {
        return false;
    };
    if version != persistence_fjall::KEY_FORMAT_VERSION || rest.len() < 2 {
        return false;
    }
    let family_len = usize::from(u16::from_be_bytes([rest[0], rest[1]]));
    let Some(after_family) = 2usize.checked_add(family_len).and_then(|i| rest.get(i..)) else {
        return false;
    };
    if after_family.len() < 5 || after_family[0] != 0x01 {
        return false;
    }
    let part0_len = u32::from_be_bytes([
        after_family[1],
        after_family[2],
        after_family[3],
        after_family[4],
    ]) as usize;
    let Some(part0) = 5usize
        .checked_add(part0_len)
        .and_then(|end| after_family.get(5..end))
    else {
        return false;
    };
    part0 == scope.as_bytes()
}
