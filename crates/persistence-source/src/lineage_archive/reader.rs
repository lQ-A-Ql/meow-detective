use super::{
    index_key, indexes, merkle, node_key, open_store, record_key, storage_error, Error, Index,
    NativeRecord, Result,
};
use domain::evidence_lineage::{EvidenceKind, EvidenceRef, ExecutionEvidenceLink};
use persistence_fjall::{KeyspaceName, ScanDirection, SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::{
    ArchiveRead, ArchiveRegistrationInput, ArchiveSeal,
    LineageArchiveIndexedRecord as IndexedRecord, LineageArchiveRegistration as Registration,
    VerifiedArchiveRecords,
};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::Path,
    sync::Arc,
};

struct Reader {
    store: Arc<SourceStore>,
    view: RefCell<ReadView>,
}

struct PreparedRow {
    execution: ExecutionEvidenceLink,
    subject: EvidenceRef,
    fixed_inputs: Vec<EvidenceRef>,
}

struct PrefixBudget {
    remaining: usize,
}

impl PrefixBudget {
    fn admit(&mut self, encoded_bytes: usize) -> bool {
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

struct VerifiedRecords {
    snapshot: SourceReadSnapshot,
    seal: ArchiveSeal,
    prefix: Vec<PreparedRow>,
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
            super::scan::walk_records(&self.snapshot, &self.seal, prefix_count, |_, bytes| {
                let row = super::scan::decode_record(&self.seal, bytes)?;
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
const ARCHIVE_CACHE_SCOPES: usize = 32;
type RecordCacheKey = (usize, u64);
type NodeCacheKey = (usize, u16, u64);
const PROOF_NODE_CACHE_LIMIT: usize = 8192;
const PROOF_CACHE_MAX_LEVEL_WIDTH: u64 = 4096;
const RECORD_CACHE_LIMIT: usize = 256;
const RECORD_CACHE_BYTES: usize = 2 * 1024 * 1024;

struct CachedRecord {
    bytes: Vec<u8>,
    siblings: Vec<merkle::Hash>,
    record: NativeRecord,
    charge: usize,
}

#[derive(Default)]
struct ArchiveReadCache {
    records: HashMap<RecordCacheKey, CachedRecord>,
    order: VecDeque<RecordCacheKey>,
    bytes: usize,
}

impl ArchiveReadCache {
    fn remember(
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
pub(super) struct ProofNodes {
    scopes: Vec<String>,
    nodes: HashMap<NodeCacheKey, merkle::Hash>,
    order: VecDeque<NodeCacheKey>,
    verified_records: ArchiveReadCache,
}

impl ProofNodes {
    fn scope(&mut self, storage_key: &str) -> usize {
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

    fn get(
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

struct ReadView {
    sequence: u64,
    snapshot: SourceReadSnapshot,
    seals: Vec<ArchiveSeal>,
    proof_nodes: ProofNodes,
}

impl ReadView {
    fn new(store: &SourceStore) -> Self {
        Self {
            sequence: store.database().visible_sequence(),
            snapshot: store.database().read_snapshot(),
            seals: Vec::new(),
            proof_nodes: ProofNodes::default(),
        }
    }

    fn check_seal(&mut self, store: &SourceStore, seal: &ArchiveSeal) -> Result<()> {
        if self.sequence != store.database().visible_sequence() {
            *self = Self::new(store);
        }
        if !self.seals.contains(seal) {
            validate_seal(&self.snapshot, seal)?;
            if self.seals.len() == 32 {
                self.seals.remove(0);
            }
            self.seals.push(seal.clone());
        }
        Ok(())
    }
}

pub(super) fn open(root: &Path) -> Result<Box<dyn ArchiveRead>> {
    let store = open_store(root, false)?;
    let view = RefCell::new(ReadView::new(&store));
    Ok(Box::new(Reader { store, view }))
}

fn required(snapshot: &SourceReadSnapshot, key: &[u8]) -> Result<Vec<u8>> {
    snapshot
        .get(KeyspaceName::Meta, key)
        .map_err(storage_error)?
        .ok_or(Error::Conflict("missing archive entry"))
}

pub(super) fn validate_seal(snapshot: &SourceReadSnapshot, seal: &ArchiveSeal) -> Result<()> {
    let bytes = required(snapshot, &record_key(&seal.storage_key, 0)?)?;
    if seal.count == 0 || serde_json::from_slice::<ArchiveSeal>(&bytes)? != *seal {
        return Err(Error::Conflict("archive seal"));
    }
    Ok(())
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct InclusionProof {
    pub ordinal: u64,
    pub record: NativeRecord,
    pub siblings: Vec<[u8; 32]>,
    encoded: String,
}

impl InclusionProof {
    pub fn verify(&self, seal: &ArchiveSeal) -> Result<()> {
        verify_bytes(seal, self.ordinal, self.encoded.as_bytes(), &self.siblings)?;
        if serde_json::from_str::<NativeRecord>(&self.encoded)? != self.record {
            return Err(Error::Conflict("archive proof record"));
        }
        Ok(())
    }
}

fn verify_bytes(
    seal: &ArchiveSeal,
    ordinal: u64,
    bytes: &[u8],
    siblings: &[merkle::Hash],
) -> Result<()> {
    if ordinal == 0 || ordinal > seal.count {
        return Err(Error::Invalid("proof position"));
    }
    let mut hash = merkle::leaf(&seal.manifest, ordinal, bytes);
    let mut pos = ordinal - 1;
    let mut width = seal.count;
    let mut siblings = siblings.iter();
    while width > 1 {
        if (pos ^ 1) < width {
            let sibling = siblings
                .next()
                .ok_or(Error::Invalid("missing proof node"))?;
            hash = if pos.is_multiple_of(2) {
                merkle::parent(&hash, sibling)
            } else {
                merkle::parent(sibling, &hash)
            };
        }
        pos /= 2;
        width = width.div_ceil(2);
    }
    if siblings.next().is_some() || hex::encode(hash) != seal.root {
        return Err(Error::Conflict("archive inclusion proof"));
    }
    Ok(())
}

pub fn inclusion_proof(
    root: &Path,
    registration: &Registration,
    ordinal: u64,
) -> Result<InclusionProof> {
    let store = open_store(root, false)?;
    let snapshot = store.database().read_snapshot();
    validate_seal(&snapshot, &registration.seal)?;
    let (bytes, siblings) = verified_record(&snapshot, &registration.seal, ordinal)?;
    let encoded =
        String::from_utf8(bytes).map_err(|_| Error::Invalid("archive record encoding"))?;
    Ok(InclusionProof {
        ordinal,
        record: serde_json::from_str(&encoded)?,
        encoded,
        siblings,
    })
}

fn verified_record(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    ordinal: u64,
) -> Result<(Vec<u8>, Vec<merkle::Hash>)> {
    verified_record_with(snapshot, seal, ordinal, |level, position, _| {
        proof_node(snapshot, seal, level, position)
    })
}

fn proof_node(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    level: u16,
    position: u64,
) -> Result<merkle::Hash> {
    let key = node_key(&seal.storage_key, level, position)?;
    required(snapshot, &key)?
        .try_into()
        .map_err(|_| Error::Invalid("archive node"))
}

fn verified_record_with(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    ordinal: u64,
    mut node: impl FnMut(u16, u64, u64) -> Result<merkle::Hash>,
) -> Result<(Vec<u8>, Vec<merkle::Hash>)> {
    if ordinal == 0 || ordinal > seal.count {
        return Err(Error::Invalid("archive ordinal"));
    }
    let bytes = required(snapshot, &record_key(&seal.storage_key, ordinal)?)?;
    let mut siblings = Vec::new();
    let mut pos = ordinal - 1;
    let mut level = 0;
    let mut width = seal.count;
    while width > 1 {
        if (pos ^ 1) < width {
            siblings.push(node(level, pos ^ 1, width)?);
        }
        level += 1;
        pos /= 2;
        width = width.div_ceil(2);
    }
    verify_bytes(seal, ordinal, &bytes, &siblings)?;
    Ok((bytes, siblings))
}

pub(super) fn scan_index(
    snapshot: &SourceReadSnapshot,
    nodes: &mut ProofNodes,
    seal: &ArchiveSeal,
    (index, id): (Index, &str),
    cursor: Option<u64>,
    direction: ScanDirection,
    limit: usize,
) -> Result<Vec<IndexedRecord>> {
    let scope = &seal.storage_key;
    let prefix = index_key(scope, index, id, None)?;
    let cursor = cursor
        .map(|n| index_key(scope, index, id, Some(n)))
        .transpose()?;
    let entries = snapshot
        .keyset(
            KeyspaceName::Meta,
            &prefix,
            cursor.as_deref(),
            direction,
            limit,
        )
        .map_err(storage_error)?;
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let cache_scope = nodes.scope(scope);
    let mut result = Vec::with_capacity(entries.len());
    for entry in entries {
        let ordinal = u64::from_be_bytes(
            entry
                .value
                .try_into()
                .map_err(|_| Error::Invalid("index ordinal"))?,
        );
        if entry.key != index_key(scope, index, id, Some(ordinal))? {
            return Err(Error::Conflict("archive index position"));
        }
        let cache_key = (cache_scope, ordinal);
        let (record, raw) = if let Some(cached) = nodes.verified_records.records.get(&cache_key) {
            // Never reuse a validation decision. Recheck the root against
            // the original bytes and indexed identity even on a cache hit.
            verify_bytes(seal, ordinal, &cached.bytes, &cached.siblings)?;
            (cached.record.clone(), None)
        } else {
            let (bytes, siblings) =
                verified_record_with(snapshot, seal, ordinal, |level, position, width| {
                    nodes.get((cache_scope, level, position), width, || {
                        proof_node(snapshot, seal, level, position)
                    })
                })?;
            let record: NativeRecord = serde_json::from_slice(&bytes)?;
            (record, Some((bytes, siblings)))
        };
        if !indexes(&record)?
            .iter()
            .any(|(stored, key)| *stored == index && key == id)
        {
            return Err(Error::Conflict("archive index identity"));
        }
        if let Some((bytes, siblings)) = raw {
            nodes
                .verified_records
                .remember(cache_key, bytes, siblings, &record);
        }
        result.push(IndexedRecord { ordinal, record });
    }
    Ok(result)
}

impl ArchiveRead for Reader {
    fn latest_head(
        &self,
        registration: &Registration,
        id: &str,
        changes_only: bool,
    ) -> Result<Option<IndexedRecord>> {
        let mut view = self.view.borrow_mut();
        let seal = &registration.seal;
        view.check_seal(&self.store, seal)?;
        let ReadView {
            snapshot,
            proof_nodes,
            ..
        } = &mut *view;
        let mut before = None;
        while let Some(hit) = scan_index(
            snapshot,
            proof_nodes,
            seal,
            (Index::Head, id),
            before,
            ScanDirection::Reverse,
            1,
        )?
        .pop()
        {
            if !changes_only || hit.record.head_changed() {
                return Ok(Some(hit));
            }
            before = Some(hit.ordinal);
        }
        Ok(None)
    }

    fn scan(
        &self,
        registration: &Registration,
        index: Index,
        id: &str,
        after: u64,
        limit: usize,
    ) -> Result<Vec<IndexedRecord>> {
        let mut view = self.view.borrow_mut();
        let seal = &registration.seal;
        view.check_seal(&self.store, seal)?;
        let ReadView {
            snapshot,
            proof_nodes,
            ..
        } = &mut *view;
        scan_index(
            snapshot,
            proof_nodes,
            seal,
            (index, id),
            Some(after),
            ScanDirection::Forward,
            limit,
        )
    }

    fn verify(&self, registration: &Registration) -> Result<()> {
        let snapshot = self.store.database().read_snapshot();
        let seal = &registration.seal;
        validate_seal(&snapshot, seal)?;
        super::scan::records(&snapshot, seal, None)?;
        if super::scan::index_digest(&snapshot, &seal.storage_key)? != seal.index_digest {
            return Err(Error::Conflict("archive indexes"));
        }
        Ok(())
    }

    fn pin_verified_records(
        &self,
        seal: &ArchiveSeal,
        cancel: &std::sync::atomic::AtomicBool,
        predecode_bytes: usize,
    ) -> Result<Box<dyn VerifiedArchiveRecords>> {
        let check = || {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(Error::Database(persistence_sqlite::DbError::ReadCancelled));
            }
            Ok(())
        };
        check()?;
        let snapshot = self.store.database().read_snapshot();
        validate_seal(&snapshot, seal)?;
        let mut budget = PrefixBudget {
            remaining: predecode_bytes,
        };
        let mut prefix = Vec::new();
        super::scan::verify_record_bytes(&snapshot, seal, |bytes| {
            check()?;
            if budget.admit(bytes.len()) {
                let row = super::scan::decode_record(seal, bytes)?;
                let definition = row.version.definition();
                if !matches!(
                    definition.subject.kind(),
                    EvidenceKind::Artifact | EvidenceKind::Timeline
                ) {
                    return Err(Error::Binding("processing archive evidence"));
                }
                prefix.push(PreparedRow {
                    execution: row.execution,
                    subject: definition.subject.clone(),
                    fixed_inputs: definition.fixed_inputs.clone(),
                });
            }
            Ok(())
        })?;
        if super::scan::index_digest_checked(&snapshot, &seal.storage_key, check)?
            != seal.index_digest
        {
            return Err(Error::Conflict("archive indexes"));
        }
        Ok(Box::new(VerifiedRecords {
            snapshot,
            seal: seal.clone(),
            prefix,
        }))
    }

    fn verify_records(
        &self,
        registration: &Registration,
        visit: &mut dyn FnMut(&NativeRecord) -> Result<()>,
    ) -> Result<()> {
        let snapshot = self.store.database().read_snapshot();
        validate_seal(&snapshot, &registration.seal)?;
        super::scan::records(&snapshot, &registration.seal, Some(visit))?;
        if super::scan::index_digest(&snapshot, &registration.seal.storage_key)?
            != registration.seal.index_digest
        {
            return Err(Error::Conflict("archive indexes"));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/lineage_archive_reader.rs"]
mod tests;
