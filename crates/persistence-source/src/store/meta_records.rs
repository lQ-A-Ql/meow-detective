//! Content-bound idempotent metadata records stored in the source metadata keyspace.
//!
//! Used by lineage pagination, range-trace spooling, and native read traces without
//! exposing raw Fjall keyspaces, envelopes, or write actions outside `persistence-source`.

use persistence_fjall::{
    encode_key, KeyPart, KeyspaceName, ScanDirection, VersionedEnvelope, WriteAction,
};

use super::WriteDurability;
use crate::runtime::{ReadWriteSourceStorageHandle, SourceStorageHandle, StorageRuntimeError};

/// Strongly-typed key component for a metadata record key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetaKeySegment<'a> {
    Text(&'a str),
    U64(u64),
}

/// Versioned metadata record persisted under a domain family and key segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaRecord {
    pub record_kind: String,
    pub schema_version: u16,
    pub record_id: String,
    pub source_id: String,
    pub revision: u64,
    pub payload: Vec<u8>,
}

/// Result of an idempotent metadata write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaWriteOutcome {
    Written,
    Unchanged,
    Conflict,
}

/// Single entry in a metadata batch write.
pub struct MetaBatchEntry<'a> {
    pub family: &'a str,
    pub segments: Vec<MetaKeySegment<'a>>,
    pub record: MetaRecord,
}

/// Bounded page of scanned metadata records.
#[derive(Debug, Clone)]
pub struct MetaRecordPage {
    pub records: Vec<MetaRecord>,
    pub next_cursor: Option<Vec<u8>>,
}

impl From<VersionedEnvelope> for MetaRecord {
    fn from(value: VersionedEnvelope) -> Self {
        Self {
            record_kind: value.record_kind,
            schema_version: value.schema_version,
            record_id: value.record_id,
            source_id: value.source_id,
            revision: value.revision,
            payload: value.payload,
        }
    }
}

impl MetaRecord {
    fn into_envelope(self) -> VersionedEnvelope {
        VersionedEnvelope::new(
            self.record_kind,
            self.schema_version,
            self.record_id,
            self.source_id,
            self.revision,
            self.payload,
        )
    }
}

fn encode_segments(
    family: &str,
    segments: &[MetaKeySegment<'_>],
) -> Result<Vec<u8>, StorageRuntimeError> {
    let parts = segments
        .iter()
        .map(|segment| match segment {
            MetaKeySegment::Text(value) => KeyPart::Text((*value).to_owned()),
            MetaKeySegment::U64(value) => KeyPart::U64(*value),
        })
        .collect::<Vec<_>>();
    encode_key(family, &parts).map_err(StorageRuntimeError::Source)
}

pub fn read_meta_record<Mode>(
    handle: &SourceStorageHandle<Mode>,
    family: &str,
    segments: &[MetaKeySegment<'_>],
) -> Result<Option<MetaRecord>, StorageRuntimeError> {
    let key = encode_segments(family, segments)?;
    let envelope = handle.read_envelope(&handle.snapshot(), KeyspaceName::Meta, &key)?;
    Ok(envelope.map(MetaRecord::from))
}

pub fn write_meta_record_idempotent(
    handle: &ReadWriteSourceStorageHandle,
    family: &str,
    segments: &[MetaKeySegment<'_>],
    record: MetaRecord,
    durability: WriteDurability,
    independent: bool,
) -> Result<MetaWriteOutcome, StorageRuntimeError> {
    let key = encode_segments(family, segments)?;
    let envelope = record.into_envelope();
    if let Some(prior) = handle.read_envelope(&handle.snapshot(), KeyspaceName::Meta, &key)? {
        return Ok(if prior == envelope {
            MetaWriteOutcome::Unchanged
        } else {
            MetaWriteOutcome::Conflict
        });
    }
    let mode = durability.into_persist_mode();
    if independent {
        let action = WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key,
            value: envelope.encode().map_err(StorageRuntimeError::Source)?,
        };
        handle
            .source_store()
            .database()
            .write_batch_independent(&[action], mode)
            .map_err(StorageRuntimeError::Source)?;
    } else {
        handle
            .source_store()
            .write_envelope(KeyspaceName::Meta, key, &envelope, mode)
            .map_err(StorageRuntimeError::Source)?;
    }
    Ok(MetaWriteOutcome::Written)
}

pub fn write_meta_records_batch(
    handle: &ReadWriteSourceStorageHandle,
    entries: Vec<MetaBatchEntry<'_>>,
    durability: WriteDurability,
    independent: bool,
) -> Result<(), StorageRuntimeError> {
    if entries.is_empty() {
        return Ok(());
    }
    let mut actions = Vec::with_capacity(entries.len());
    for entry in entries {
        let key = encode_segments(entry.family, &entry.segments)?;
        let value = entry
            .record
            .into_envelope()
            .encode()
            .map_err(StorageRuntimeError::Source)?;
        actions.push(WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key,
            value,
        });
    }
    let mode = durability.into_persist_mode();
    let database = handle.source_store().database();
    if independent {
        database
            .write_batch_independent(&actions, mode)
            .map_err(StorageRuntimeError::Source)?;
    } else {
        database
            .write_batch(&actions, mode)
            .map_err(StorageRuntimeError::Source)?;
    }
    Ok(())
}

pub fn write_meta_records_batch_idempotent(
    handle: &ReadWriteSourceStorageHandle,
    entries: Vec<MetaBatchEntry<'_>>,
    durability: WriteDurability,
    independent: bool,
) -> Result<MetaWriteOutcome, StorageRuntimeError> {
    if entries.is_empty() {
        return Ok(MetaWriteOutcome::Unchanged);
    }
    use std::collections::{btree_map::Entry, BTreeMap};
    let mut records = BTreeMap::new();
    for entry in entries {
        let key = encode_segments(entry.family, &entry.segments)?;
        match records.entry(key) {
            Entry::Occupied(prior) if prior.get() != &entry.record => {
                return Ok(MetaWriteOutcome::Conflict);
            }
            Entry::Occupied(_) => {}
            Entry::Vacant(slot) => {
                slot.insert(entry.record);
            }
        }
    }
    let snapshot = handle.snapshot();
    let mut actions = Vec::with_capacity(records.len());
    for (key, record) in records {
        let envelope = record.into_envelope();
        if let Some(prior) = handle.read_envelope(&snapshot, KeyspaceName::Meta, &key)? {
            if prior != envelope {
                return Ok(MetaWriteOutcome::Conflict);
            }
            continue;
        }
        actions.push(WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key,
            value: envelope.encode().map_err(StorageRuntimeError::Source)?,
        });
    }
    let mode = durability.into_persist_mode();
    if actions.is_empty() {
        if durability != WriteDurability::Buffered {
            handle.persist(mode)?;
        }
        return Ok(MetaWriteOutcome::Unchanged);
    }
    let database = handle.source_store().database();
    if independent {
        database
            .write_batch_independent(&actions, mode)
            .map_err(StorageRuntimeError::Source)?;
    } else {
        database
            .write_batch(&actions, mode)
            .map_err(StorageRuntimeError::Source)?;
    }
    Ok(MetaWriteOutcome::Written)
}

pub fn scan_meta_records_by_prefix<Mode>(
    handle: &SourceStorageHandle<Mode>,
    family: &str,
    prefix_segments: &[MetaKeySegment<'_>],
    cursor: Option<&[u8]>,
    limit_rows: usize,
    limit_bytes: usize,
) -> Result<MetaRecordPage, StorageRuntimeError> {
    let prefix = encode_segments(family, prefix_segments)?;
    let snapshot = handle.snapshot();
    let page = snapshot
        .keyset_bounded(
            KeyspaceName::Meta,
            &prefix,
            cursor,
            ScanDirection::Forward,
            limit_rows,
            limit_bytes,
        )
        .map_err(StorageRuntimeError::Source)?;
    let mut records = Vec::with_capacity(page.entries.len());
    for entry in page.entries {
        let envelope =
            VersionedEnvelope::decode(&entry.value).map_err(StorageRuntimeError::Source)?;
        records.push(MetaRecord::from(envelope));
    }
    Ok(MetaRecordPage {
        records,
        next_cursor: page.next_cursor,
    })
}
