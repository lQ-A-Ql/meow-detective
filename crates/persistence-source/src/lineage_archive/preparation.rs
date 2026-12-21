use super::{encode_key, record_key, scan, storage_error, Error, KeyPart, Result, SourceStore};
use persistence_fjall::{KeyspaceName, PersistMode};
use persistence_sqlite::repositories::lineage_archive::ArchiveSeal;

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
) -> Result<Option<ArchiveSeal>> {
    let snapshot = store.database().read_snapshot();
    let Some(bytes) = snapshot
        .get(KeyspaceName::Meta, &key(manifest, prior_sequence)?)
        .map_err(storage_error)?
    else {
        return Ok(None);
    };
    let seal: ArchiveSeal = serde_json::from_slice(&bytes)?;
    if seal.manifest != manifest || seal.prior_sequence != prior_sequence {
        return Err(Error::Conflict("prepared archive identity"));
    }
    Ok(Some(seal))
}

pub(super) fn verify(store: &SourceStore, seal: &ArchiveSeal) -> Result<()> {
    let snapshot = store.database().read_snapshot();
    let bytes = snapshot
        .get(KeyspaceName::Meta, &record_key(&seal.storage_key, 0)?)
        .map_err(storage_error)?
        .ok_or(Error::NotFound("prepared archive seal"))?;
    if serde_json::from_slice::<ArchiveSeal>(&bytes)? != *seal {
        return Err(Error::Conflict("prepared archive seal"));
    }
    scan::records(&snapshot, seal, None)?;
    if scan::index_digest(&snapshot, &seal.storage_key)? != seal.index_digest {
        return Err(Error::Conflict("prepared archive indexes"));
    }
    store
        .database()
        .persist(PersistMode::SyncAll)
        .map_err(storage_error)
}
