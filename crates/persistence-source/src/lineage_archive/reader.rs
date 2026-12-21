use super::{
    index_key, indexes, merkle, node_key, open_store, record_key, storage_error, Error, Index,
    NativeRecord, Result,
};
use persistence_fjall::{KeyspaceName, ScanDirection, SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::lineage_archive::{
    ArchiveRead, ArchiveSeal, IndexedRecord, Registration,
};
use std::{path::Path, sync::Arc};

struct Reader(Arc<SourceStore>);

pub(super) fn open(root: &Path) -> Result<Box<dyn ArchiveRead>> {
    Ok(Box::new(Reader(open_store(root, false)?)))
}

fn required(snapshot: &SourceReadSnapshot, key: &[u8]) -> Result<Vec<u8>> {
    snapshot
        .get(KeyspaceName::Meta, key)
        .map_err(storage_error)?
        .ok_or(Error::NotFound("archive entry"))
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
}

impl InclusionProof {
    pub fn verify(&self, seal: &ArchiveSeal) -> Result<()> {
        if self.ordinal == 0 || self.ordinal > seal.count {
            return Err(Error::Invalid("proof position"));
        }
        let bytes = serde_json::to_vec(&self.record)?;
        let mut hash = merkle::leaf(&seal.manifest, self.ordinal, &bytes);
        let mut pos = self.ordinal - 1;
        let mut width = seal.count;
        let mut siblings = self.siblings.iter();
        while width > 1 {
            if (pos ^ 1) < width {
                let sibling = siblings
                    .next()
                    .ok_or(Error::Invalid("missing proof node"))?;
                hash = if pos % 2 == 0 {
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
}

pub fn inclusion_proof(
    root: &Path,
    registration: &Registration,
    ordinal: u64,
) -> Result<InclusionProof> {
    let store = open_store(root, false)?;
    let snapshot = store.database().read_snapshot();
    validate_seal(&snapshot, &registration.seal)?;
    proof(&snapshot, &registration.seal, ordinal)
}

fn proof(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    ordinal: u64,
) -> Result<InclusionProof> {
    if ordinal == 0 || ordinal > seal.count {
        return Err(Error::Invalid("archive ordinal"));
    }
    let bytes = required(snapshot, &record_key(&seal.storage_key, ordinal)?)?;
    let record = serde_json::from_slice(&bytes)?;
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
    let proof = InclusionProof {
        ordinal,
        record,
        siblings,
    };
    proof.verify(seal)?;
    Ok(proof)
}

impl ArchiveRead for Reader {
    fn scan(
        &self,
        registration: &Registration,
        index: Index,
        id: &str,
        after: u64,
        limit: usize,
    ) -> Result<Vec<IndexedRecord>> {
        let snapshot = self.0.database().read_snapshot();
        let seal = &registration.seal;
        validate_seal(&snapshot, seal)?;
        let scope = &seal.storage_key;
        let prefix = index_key(scope, index, id, None)?;
        let cursor = index_key(scope, index, id, Some(after))?;
        let entries = snapshot
            .keyset(
                KeyspaceName::Meta,
                &prefix,
                Some(&cursor),
                ScanDirection::Forward,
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
            let record = proof(&snapshot, seal, ordinal)?.record;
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

    fn verify(&self, registration: &Registration) -> Result<()> {
        let snapshot = self.0.database().read_snapshot();
        let seal = &registration.seal;
        validate_seal(&snapshot, seal)?;
        super::scan::records(&snapshot, seal, None)?;
        if super::scan::index_digest(&snapshot, &seal.storage_key)? != seal.index_digest {
            return Err(Error::Conflict("archive indexes"));
        }
        Ok(())
    }

    fn verify_records(
        &self,
        registration: &Registration,
        visit: &mut dyn FnMut(&NativeRecord) -> Result<()>,
    ) -> Result<()> {
        let snapshot = self.0.database().read_snapshot();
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
