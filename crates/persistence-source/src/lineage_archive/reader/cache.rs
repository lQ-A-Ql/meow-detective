use super::super::{merkle, scan, NativeRecord, Result};
use domain::evidence_lineage::{EvidenceRef, ExecutionEvidenceLink};
use persistence_fjall::SourceReadSnapshot;
use persistence_sqlite::repositories::{
    ArchiveRegistrationInput, ArchiveSeal, VerifiedArchiveRecords,
};
use std::collections::{HashMap, VecDeque};

pub(super) struct PreparedRow {
    pub(super) execution: ExecutionEvidenceLink,
    pub(super) subject: EvidenceRef,
    pub(super) fixed_inputs: Vec<EvidenceRef>,
}

pub(super) struct PrefixBudget {
    pub(super) remaining: usize,
}

impl PrefixBudget {
    pub(super) fn admit(&mut self, encoded_bytes: usize) -> bool {
        // Charge the retained reference fields and amortized Vec/owned allocations.
        let charge = encoded_bytes
            .saturating_mul(4)
            .saturating_add(std::mem::size_of::<PreparedRow>() * 2);
        if let Some(remaining) = self.remaining.checked_sub(charge) {
            self.remaining = remaining;
            true
        } else {
            // Prefix only: once full, do not decode any later row during preflight.
            self.remaining = 0;
            false
        }
    }
}

pub(super) struct VerifiedRecords {
    pub(super) snapshot: SourceReadSnapshot,
    pub(super) seal: ArchiveSeal,
    pub(super) prefix: Vec<PreparedRow>,
}

impl VerifiedArchiveRecords for VerifiedRecords {
    fn visit(
        &self,
        visit: &mut dyn FnMut(ArchiveRegistrationInput<'_>) -> Result<()>,
    ) -> Result<()> {
        for row in &self.prefix {
            visit(ArchiveRegistrationInput {
                execution: &row.execution,
                subject: &row.subject,
                fixed_inputs: &row.fixed_inputs,
            })?;
        }
        let prefix_count = self.prefix.len() as u64;
        let mut streamed_bytes = 0u64;
        let mut streamed_records = 0u64;
        let result = if prefix_count == self.seal.count {
            Ok(())
        } else {
            scan::walk_records(&self.snapshot, &self.seal, prefix_count, |_, bytes| {
                let row = scan::decode_record(&self.seal, bytes)?;
                streamed_bytes = streamed_bytes.saturating_add(bytes.len() as u64);
                streamed_records += 1;
                let definition = row.version.definition();
                visit(ArchiveRegistrationInput {
                    execution: &row.execution,
                    subject: &definition.subject,
                    fixed_inputs: &definition.fixed_inputs,
                })
            })
        };
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveRegistrationDecode",
            facts = self.seal.count, predecoded_records = prefix_count, streamed_records,
            streamed_bytes, succeeded = result.is_ok(), "archive registration decode work");
        result
    }
}

// Cache raw upper-level node bytes from the current snapshot, never
// validation conclusions. Limits are shared by all active archive scopes.
pub(super) const ARCHIVE_CACHE_SCOPES: usize = 32;
type RecordCacheKey = (usize, u64);
type NodeCacheKey = (usize, u16, u64);
pub(super) const PROOF_NODE_CACHE_LIMIT: usize = 8192;
pub(super) const PROOF_CACHE_MAX_LEVEL_WIDTH: u64 = 4096;
const RECORD_CACHE_LIMIT: usize = 256;
const RECORD_CACHE_BYTES: usize = 2 * 1024 * 1024;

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
