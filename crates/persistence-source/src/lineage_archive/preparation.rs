use super::{encode_key, record_key, scan, storage_error, Error, KeyPart, Result, SourceStore};
use persistence_fjall::{KeyspaceName, SourceReadSnapshot};
use persistence_sqlite::repositories::lineage_archive::ArchiveSeal;

pub(super) struct Prepared {
    pub seal: ArchiveSeal,
    pub snapshot: SourceReadSnapshot,
}

pub(super) fn key(manifest: &str, prior_sequence: u64) -> Result<Vec<u8>> {
    encode_key(
        "lineage.prepared.v1",
        &[KeyPart::Text(manifest.into()), KeyPart::U64(prior_sequence)],
    )
    .map_err(storage_error)
}

pub(super) fn find(
    store: &SourceStore,
    manifest: &str,
    prior_sequence: u64,
    receipt: &domain::evidence_lineage::ReceiptRef,
    kind: &str,
    count: u64,
) -> Result<Option<Prepared>> {
    let snapshot = store.database().read_snapshot();
    let Some(bytes) = snapshot
        .get(KeyspaceName::Meta, &key(manifest, prior_sequence)?)
        .map_err(storage_error)?
    else {
        return Ok(None);
    };
    let Ok(seal) = serde_json::from_slice::<ArchiveSeal>(&bytes) else {
        return Ok(None);
    };
    let source = receipt.generation().source_revision();
    if seal.manifest != manifest
        || seal.prior_sequence != prior_sequence
        || seal.receipt_id != receipt.id()
        || seal.source_id != source.source_id
        || seal.revision != source.revision
        || seal.kind != kind
        || seal.count != count
        || seal.storage_key.len() != 64
        || !seal.storage_key.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Ok(None);
    }
    match verify(&snapshot, &seal) {
        Ok(()) => Ok(Some(Prepared { seal, snapshot })),
        Err(Error::Conflict(_) | Error::Invalid(_) | Error::NotFound(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

fn verify(snapshot: &SourceReadSnapshot, seal: &ArchiveSeal) -> Result<()> {
    let bytes = snapshot
        .get(KeyspaceName::Meta, &record_key(&seal.storage_key, 0)?)
        .map_err(storage_error)?
        .ok_or(Error::NotFound("prepared archive seal"))?;
    if serde_json::from_slice::<ArchiveSeal>(&bytes)? != *seal {
        return Err(Error::Conflict("prepared archive seal"));
    }
    scan::records(snapshot, seal, None)?;
    if scan::index_digest(snapshot, &seal.storage_key)? != seal.index_digest {
        return Err(Error::Conflict("prepared archive indexes"));
    }
    Ok(())
}
