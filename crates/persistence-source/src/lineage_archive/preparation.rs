use super::{encode_key, reader, scan, storage_error, Error, KeyPart, Result, SourceStore};
use persistence_fjall::{KeyspaceName, SourceReadSnapshot};
use persistence_sqlite::repositories::ArchiveSeal;
use std::{sync::atomic::AtomicBool, time::Instant};

pub(super) struct Prepared {
    pub seal: ArchiveSeal,
    pub snapshot: SourceReadSnapshot,
    pub epoch: u64,
    records: Option<scan::RecordScan>,
    indexes: Option<scan::IndexVerification>,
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
    let (epoch, snapshot) = store.database().read_meta_snapshot();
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
    match reader::validate_seal(&snapshot, &seal) {
        Ok(()) => Ok(Some(Prepared {
            seal,
            snapshot,
            epoch,
            records: Some(scan::RecordScan::default()),
            indexes: Some(scan::IndexVerification::default()),
        })),
        Err(Error::Conflict(_) | Error::Invalid(_) | Error::NotFound(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

impl Prepared {
    pub(super) fn verified(&self) -> bool {
        self.indexes.is_none()
    }

    pub(super) fn advance(&mut self, cancel: &AtomicBool, until: Option<Instant>) -> Result<bool> {
        let check = || reader::scratch::check_cancel(cancel);
        check()?;
        if let Some(records) = &mut self.records {
            if !records.advance(&self.snapshot, &self.seal, until, |_, _| check())? {
                return Ok(false);
            }
            self.records = None;
        }
        if let Some(indexes) = &mut self.indexes {
            if !indexes.advance(&self.snapshot, &self.seal, until, &check)? {
                return Ok(false);
            }
            self.indexes = None;
        }
        Ok(true)
    }
}
