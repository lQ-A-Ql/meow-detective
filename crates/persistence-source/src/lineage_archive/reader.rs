use super::{
    index_key, indexes, merkle, node_key, open_store, record_key, storage_error, Error, Index,
    NativeRecord, Result,
};
use persistence_fjall::{KeyspaceName, ScanDirection, SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::{
    ArchiveRead, ArchiveSeal, LineageArchiveIndexedRecord as IndexedRecord,
    LineageArchiveRegistration as Registration, VerifiedArchiveRecords,
};
use std::{cell::RefCell, path::Path, sync::Arc};

struct Reader {
    store: Arc<SourceStore>,
    view: RefCell<ReadView>,
}

struct VerifiedRecords {
    snapshot: SourceReadSnapshot,
    seal: ArchiveSeal,
}

impl VerifiedArchiveRecords for VerifiedRecords {
    fn visit(&self, visit: &mut dyn FnMut(&NativeRecord) -> Result<()>) -> Result<()> {
        super::scan::visit_verified(&self.snapshot, &self.seal, visit)
    }
}

struct ReadView {
    sequence: u64,
    snapshot: SourceReadSnapshot,
    seals: Vec<ArchiveSeal>,
}

impl ReadView {
    fn new(store: &SourceStore) -> Self {
        Self {
            sequence: store.database().visible_sequence(),
            snapshot: store.database().read_snapshot(),
            seals: Vec::new(),
        }
    }

    fn checked_snapshot(
        &mut self,
        store: &SourceStore,
        seal: &ArchiveSeal,
    ) -> Result<&SourceReadSnapshot> {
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
        Ok(&self.snapshot)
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

fn validate_seal(snapshot: &SourceReadSnapshot, seal: &ArchiveSeal) -> Result<()> {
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
            let key = node_key(&seal.storage_key, level, pos ^ 1)?;
            siblings.push(
                required(snapshot, &key)?
                    .try_into()
                    .map_err(|_| Error::Invalid("archive node"))?,
            );
        }
        level += 1;
        pos /= 2;
        width = width.div_ceil(2);
    }
    verify_bytes(seal, ordinal, &bytes, &siblings)?;
    Ok((bytes, siblings))
}

impl Reader {
    fn scan_index(
        snapshot: &SourceReadSnapshot,
        seal: &ArchiveSeal,
        index: Index,
        id: &str,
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
            let (bytes, _) = verified_record(snapshot, seal, ordinal)?;
            let record = serde_json::from_slice(&bytes)?;
            if !indexes(&record)?
                .iter()
                .any(|(stored, key)| *stored == index && key == id)
            {
                return Err(Error::Conflict("archive index identity"));
            }
            result.push(IndexedRecord { ordinal, record });
        }
        Ok(result)
    }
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
        let snapshot = view.checked_snapshot(&self.store, seal)?;
        let mut before = None;
        while let Some(hit) = Self::scan_index(
            snapshot,
            seal,
            Index::Head,
            id,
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
        let snapshot = view.checked_snapshot(&self.store, seal)?;
        Self::scan_index(
            snapshot,
            seal,
            index,
            id,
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
        super::scan::verify_records_checked(&snapshot, seal, check, None)?;
        if super::scan::index_digest_checked(&snapshot, &seal.storage_key, check)?
            != seal.index_digest
        {
            return Err(Error::Conflict("archive indexes"));
        }
        Ok(Box::new(VerifiedRecords {
            snapshot,
            seal: seal.clone(),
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
