mod cache;
mod prepared_lookup;
mod reference_lookup;
mod registration;
pub(super) mod scratch;
pub(in crate::lineage_archive) mod verified_cache;

use super::{
    index_key, matches_index, merkle, node_key, open_store, record_key, storage_error, Error,
    Index, NativeRecord, Result,
};
pub(super) use cache::ProofNodes;
use cache::ReadView;
use persistence_fjall::{KeyspaceName, ScanDirection, SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::{
    ArchiveRead, ArchiveSeal, HistoricalAssertionLookup, HistoricalRecordLookup,
    HistoricalReferenceKeys, HistoricalReferenceLookup,
    LineageArchiveIndexedRecord as IndexedRecord, LineageArchiveRegistration as Registration,
    VerifiedArchiveRecords,
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{atomic::AtomicBool, Arc},
};

struct Reader {
    store: Arc<SourceStore>,
    view: Rc<RefCell<Option<ReadView>>>,
    reference_history: Rc<RefCell<reference_lookup::ReferenceHistory>>,
    head_history: RefCell<super::history::HistoryMemo>,
    assertion_history: RefCell<super::history::AssertionHistoryMemo>,
    root: PathBuf,
    lookup: Rc<RefCell<prepared_lookup::PreparedIndex>>,
    verified_indexes: Rc<RefCell<verified_cache::VerifiedIndexCache>>,
}

pub(super) fn open(root: &Path) -> Result<Box<dyn ArchiveRead>> {
    let store = open_store(root, false)?;
    Ok(Box::new(Reader {
        store,
        view: Default::default(),
        reference_history: Default::default(),
        head_history: Default::default(),
        assertion_history: Default::default(),
        root: root.to_owned(),
        lookup: Default::default(),
        verified_indexes: Default::default(),
    }))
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

pub(super) fn read_verified_record(
    snapshot: &SourceReadSnapshot,
    nodes: &mut ProofNodes,
    seal: &ArchiveSeal,
    index: Index,
    id: &str,
    ordinal: u64,
) -> Result<NativeRecord> {
    let cache_scope = nodes.scope(&seal.storage_key);
    let cache_key = (cache_scope, ordinal);
    let (record, raw) = if let Some(cached) = nodes.verified_records.records.get(&cache_key) {
        // Never reuse a validation decision. Recheck the root against
        // the original bytes and indexed identity even on a cache hit.
        verify_bytes(seal, ordinal, &cached.bytes, &cached.siblings)?;
        if cached.record.execution.verification().receipt().id() != seal.receipt_id {
            return Err(Error::Conflict("archive execution receipt"));
        }
        (cached.record.clone(), None)
    } else {
        let (bytes, siblings) =
            verified_record_with(snapshot, seal, ordinal, |level, position, width| {
                nodes.get((cache_scope, level, position), width, || {
                    proof_node(snapshot, seal, level, position)
                })
            })?;
        let record = super::scan::decode_record(seal, &bytes)?;
        (record, Some((bytes, siblings)))
    };
    if !matches_index(&record, index, id)? {
        return Err(Error::Conflict("archive index identity"));
    }
    if let Some((bytes, siblings)) = raw {
        nodes
            .verified_records
            .remember(cache_key, bytes, siblings, &record);
    }
    Ok(record)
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
        let record = read_verified_record(snapshot, nodes, seal, index, id, ordinal)?;
        result.push(IndexedRecord { ordinal, record });
    }
    Ok(result)
}

impl ArchiveRead for Reader {
    fn prepare_lookup(
        &self,
        registrations: &[Registration],
        cancel: &AtomicBool,
    ) -> Result<Rc<dyn persistence_sqlite::repositories::PreparedArchiveLookup>> {
        prepared_lookup::prepare(
            &self.lookup,
            &self.view,
            &self.root,
            Arc::clone(&self.store),
            &self.verified_indexes,
            registrations,
            cancel,
        )
    }

    fn prepare_history(
        &self,
        registrations: Vec<Registration>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Box<HistoricalRecordLookup>> {
        let mut history = self.head_history.borrow_mut().prepare(
            &self.root,
            Arc::clone(&self.store),
            registrations,
            cancel,
        )?;
        Ok(Box::new(move |index, key| history.lookup(index, key)))
    }

    fn prepare_assertion_history(
        &self,
        registrations: Vec<Registration>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Box<HistoricalAssertionLookup>> {
        let mut history = self.assertion_history.borrow_mut().prepare_with_verified(
            &self.root,
            Arc::clone(&self.store),
            registrations,
            cancel,
            Some(&self.verified_indexes),
        )?;
        Ok(Box::new(move |index, key| history.lookup(index, key)))
    }

    fn latest_head(
        &self,
        registration: &Registration,
        id: &str,
        changes_only: bool,
    ) -> Result<Option<IndexedRecord>> {
        let mut slot = self.view.borrow_mut();
        let view = slot.get_or_insert_with(|| ReadView::new(&self.store));
        let seal = &registration.seal;
        view.check_seal(&self.store, seal)?;
        let ReadView {
            snapshot,
            proof_nodes,
            ..
        } = view;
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
        let mut slot = self.view.borrow_mut();
        let view = slot.get_or_insert_with(|| ReadView::new(&self.store));
        let seal = &registration.seal;
        view.check_seal(&self.store, seal)?;
        let ReadView {
            snapshot,
            proof_nodes,
            ..
        } = view;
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

    fn prepare_reference_lookup(
        &self,
        scope: &domain::structure::SourceRevisionRef,
        registrations: &[Registration],
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(Rc<HistoricalReferenceKeys>, Box<HistoricalReferenceLookup>)> {
        reference_lookup::prepare(
            &self.reference_history,
            &self.root,
            &self.store,
            &self.verified_indexes,
            scope,
            registrations,
            cancel,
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

    fn prepare_verified_records(
        &self,
        seal: &ArchiveSeal,
        cancel: &std::sync::atomic::AtomicBool,
        published_parents: &mut dyn FnMut(
            &[&domain::evidence_lineage::EvidenceRef],
        ) -> Result<Vec<bool>>,
    ) -> Result<Box<dyn VerifiedArchiveRecords>> {
        let check = || scratch::check_cancel(cancel);
        check()?;
        let (stable_epoch, snapshot) = verified_cache::stable_snapshot(&self.store);
        validate_seal(&snapshot, seal)?;
        let mut writer = registration::RegistrationWriter::open(&self.root)?;
        let profile = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
        let record_started = profile.then(std::time::Instant::now);
        let mut decode_ns = 0u128;
        let mut prepare_ns = 0u128;
        let mut records: Vec<registration::RegistrationRecord> = Vec::new();
        let mut batch_bytes = 0;
        let mut flush = |records: &mut Vec<registration::RegistrationRecord>| {
            check()?;
            let started = profile.then(std::time::Instant::now);
            writer.push_batch(records, published_parents)?;
            if let Some(started) = started {
                prepare_ns += started.elapsed().as_nanos();
            }
            records.clear();
            Ok::<_, Error>(())
        };
        super::scan::verify_record_bytes(&snapshot, seal, |bytes| {
            check()?;
            if !records.is_empty()
                && (records.len() == registration::REGISTRATION_BATCH_ROWS
                    || batch_bytes + bytes.len() > registration::REGISTRATION_BATCH_BYTES)
            {
                flush(&mut records)?;
                batch_bytes = 0;
            }
            let started = profile.then(std::time::Instant::now);
            records.push(registration::decode_registration_record(seal, bytes)?);
            if let Some(started) = started {
                decode_ns += started.elapsed().as_nanos();
            }
            batch_bytes += bytes.len();
            Ok(())
        })?;
        flush(&mut records)?;
        let record_ns = record_started.map_or(0, |started| started.elapsed().as_nanos());
        let index_started = profile.then(std::time::Instant::now);
        super::scan::verify_full_indexes_checked(&snapshot, seal, &check)?;
        if let Some(epoch) = stable_epoch {
            self.verified_indexes
                .borrow_mut()
                .record(epoch, &seal.storage_key);
        }
        let index_ns = index_started.map_or(0, |started| started.elapsed().as_nanos());
        let finish_started = profile.then(std::time::Instant::now);
        let prepared = writer.finish(seal.count)?;
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveVerifyDetail",
            facts=seal.count, decode_ns=decode_ns as u64,
            record_scan_and_proof_ns=record_ns.saturating_sub(decode_ns + prepare_ns) as u64,
            prepare_ns=prepare_ns as u64, index_scan_ns=index_ns as u64,
            finish_ns=finish_started.map_or(0, |started| started.elapsed().as_nanos() as u64),
            "verified native archive and prepared registration inputs");
        check()?;
        self.reference_history
            .borrow_mut()
            .remember_verified(seal, &prepared);
        Ok(Box::new(prepared))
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
