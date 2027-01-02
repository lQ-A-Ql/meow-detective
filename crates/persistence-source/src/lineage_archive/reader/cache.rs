use super::super::{merkle, NativeRecord, Result};
use super::{validate_seal, ArchiveSeal, SourceReadSnapshot, SourceStore};
use std::collections::{HashMap, VecDeque};

// Cache raw upper-level node bytes from the current snapshot, never
// validation conclusions. Limits are shared by all active archive scopes.
pub(super) const ARCHIVE_CACHE_SCOPES: usize = 32;
type RecordCacheKey = (usize, u64);
type NodeCacheKey = (usize, u16, u64);
pub(super) const PROOF_NODE_CACHE_LIMIT: usize = 8192;
pub(super) const PROOF_CACHE_MAX_LEVEL_WIDTH: u64 = 4096;
const RECORD_CACHE_LIMIT: usize = 256;
const RECORD_CACHE_BYTES: usize = 2 * 1024 * 1024;

pub(super) struct ReadView {
    sequence: u64,
    pub(super) snapshot: SourceReadSnapshot,
    seals: Vec<ArchiveSeal>,
    pub(super) proof_nodes: ProofNodes,
}

impl ReadView {
    pub(super) fn new(store: &SourceStore) -> Self {
        Self {
            sequence: store.database().visible_sequence(),
            snapshot: store.database().read_snapshot(),
            seals: Vec::new(),
            proof_nodes: ProofNodes::default(),
        }
    }

    pub(super) fn sequence_mismatch(&self, store: &SourceStore) -> bool {
        self.sequence != store.database().visible_sequence()
    }

    pub(super) fn check_seal(&mut self, store: &SourceStore, seal: &ArchiveSeal) -> Result<()> {
        if self.sequence_mismatch(store) {
            *self = Self::new(store);
        }
        if !self.seals.contains(seal) {
            validate_seal(&self.snapshot, seal)?;
            if self.seals.len() == ARCHIVE_CACHE_SCOPES {
                self.seals.remove(0);
            }
            self.seals.push(seal.clone());
        }
        Ok(())
    }
}

pub(super) struct CachedRecord {
    pub(super) bytes: Vec<u8>,
    pub(super) siblings: Vec<merkle::Hash>,
    pub(super) record: NativeRecord,
    charge: usize,
}

#[derive(Default)]
pub(super) struct ArchiveReadCache {
    pub(super) records: HashMap<RecordCacheKey, CachedRecord>,
    order: VecDeque<RecordCacheKey>,
    bytes: usize,
}

impl ArchiveReadCache {
    pub(super) fn remember(
        &mut self,
        key: RecordCacheKey,
        bytes: Vec<u8>,
        siblings: Vec<merkle::Hash>,
        record: &NativeRecord,
    ) {
        // Charge both the encoded record and an upper estimate of its decoded
        // allocation footprint. Oversized records are read normally, not retained.
        let charge = bytes
            .capacity()
            .saturating_mul(5)
            .saturating_add(siblings.capacity() * std::mem::size_of::<merkle::Hash>())
            .saturating_add(std::mem::size_of::<CachedRecord>() * 2);
        if charge > RECORD_CACHE_BYTES {
            return;
        }
        while self.bytes + charge > RECORD_CACHE_BYTES || self.records.len() >= RECORD_CACHE_LIMIT {
            let oldest = self.order.pop_front().expect("nonempty record cache");
            let entry = self.records.remove(&oldest).expect("cached record");
            self.bytes -= entry.charge;
        }
        self.bytes += charge;
        self.order.push_back(key);
        self.records.insert(
            key,
            CachedRecord {
                bytes,
                siblings,
                record: record.clone(),
                charge,
            },
        );
    }
}

#[derive(Default)]
pub(in crate::lineage_archive) struct ProofNodes {
    pub(super) scopes: Vec<String>,
    pub(super) nodes: HashMap<NodeCacheKey, merkle::Hash>,
    order: VecDeque<NodeCacheKey>,
    pub(super) verified_records: ArchiveReadCache,
}

impl ProofNodes {
    pub(super) fn scope(&mut self, storage_key: &str) -> usize {
        if let Some(scope) = self.scopes.iter().position(|key| key == storage_key) {
            return scope;
        }
        if self.scopes.len() == ARCHIVE_CACHE_SCOPES {
            // Reset before recycling scope IDs. Snapshot changes also replace
            // the cache entirely, so no ID can alias an older record.
            *self = Self::default();
        }
        let scope = self.scopes.len();
        self.scopes.push(storage_key.to_owned());
        scope
    }

    pub(super) fn get(
        &mut self,
        key: NodeCacheKey,
        width: u64,
        load: impl FnOnce() -> Result<merkle::Hash>,
    ) -> Result<merkle::Hash> {
        if width > PROOF_CACHE_MAX_LEVEL_WIDTH {
            return load();
        }
        if let Some(hash) = self.nodes.get(&key) {
            return Ok(*hash);
        }
        let hash = load()?;
        if self.nodes.len() == PROOF_NODE_CACHE_LIMIT {
            let oldest = self.order.pop_front().expect("nonempty proof node cache");
            self.nodes.remove(&oldest);
        }
        self.order.push_back(key);
        self.nodes.insert(key, hash);
        Ok(hash)
    }
}
