use crate::{
    codec::{encode_key, KeyPart, VersionedEnvelope},
    database::{DatabaseConfig, PersistMode, SourceReadSnapshot, WriteAction},
    errors::{FjallStorageError, Result},
    keyspaces::KeyspaceName,
    scan::ScanDirection,
    source_store::SourceStore,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::Path;

mod browse;
mod browse_counts;
mod browse_cursor;
mod browse_keys;
mod catalog_batch;
mod catalog_directory;
mod catalog_keys;
mod catalog_stream;
mod fact_lookup;
mod file_feed;
mod id_feed;
mod metrics;
mod parallel;
mod path_lookup;
pub(crate) use parallel::encoded_record_bytes;
mod partition_subtree;
pub use browse::{CatalogBrowsePage, CatalogBrowseQuery};
pub use browse_keys::{catalog_order_key, CatalogSort};
pub(super) use catalog_keys::{
    decode_record, directory_key, hash_key, index_write, orphan_key, parent_key, path_key,
    record_key, root_directory_key, tombstone_key,
};
pub use catalog_stream::CatalogStreamError;

const RECORD_KIND: &str = "file_entry";
const SCHEMA_VERSION: u16 = 3;
const RECORD_FAMILY: &str = "catalog.record";
const PARENT_FAMILY: &str = "catalog.parent";
const ROOT_DIRECTORY_FAMILY: &str = "catalog.root-directory";
const PATH_FAMILY: &str = "catalog.path";
const HASH_FAMILY: &str = "catalog.hash";
const TOMBSTONE_FAMILY: &str = "catalog.tombstone";
const ORPHAN_FAMILY: &str = "catalog.orphan";
const DIRECTORY_FAMILY: &str = "catalog.directory";
const ROOT_PARENT: &str = "";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum CatalogEntryType {
    File,
    Directory,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileEntryRecord {
    pub id: String,
    pub parent_id: Option<String>,
    pub data_source_id: String,
    pub path: String,
    pub name: String,
    pub entry_type: CatalogEntryType,
    pub size: Option<u64>,
    pub ext: Option<String>,
    pub deleted: bool,
    pub hidden: bool,
    pub system: bool,
    pub read_only: bool,
    pub archive: bool,
    pub encrypted: Option<bool>,
    pub created: Option<DateTime<Utc>>,
    pub modified: Option<DateTime<Utc>>,
    pub accessed: Option<DateTime<Utc>>,
    pub changed: Option<DateTime<Utc>>,
    pub hash_sha256: Option<String>,
    pub partition_index: Option<u32>,
    pub unix_mode: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogPage {
    pub records: Vec<FileEntryRecord>,
    pub next_cursor: Option<Vec<u8>>,
}

#[derive(Clone)]
pub struct CatalogRecordStore {
    source_store: SourceStore,
}

impl CatalogRecordStore {
    pub fn upsert(&self, record: &FileEntryRecord, mode: PersistMode) -> Result<()> {
        self.upsert_batch(std::slice::from_ref(record), mode)
    }
    pub fn open(path: impl AsRef<Path>, config: DatabaseConfig) -> Result<Self> {
        Ok(Self {
            source_store: SourceStore::open(path, config)?,
        })
    }

    pub fn from_source_store(source_store: SourceStore) -> Self {
        Self { source_store }
    }

    pub fn source_store(&self) -> &SourceStore {
        &self.source_store
    }

    pub fn read_snapshot(&self) -> SourceReadSnapshot {
        self.source_store.database().read_snapshot()
    }

    pub fn get(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        record_id: &str,
    ) -> Result<Option<FileEntryRecord>> {
        let key = record_key(source_id, record_id)?;
        self.read_record(snapshot, &key, source_id, record_id)
    }

    pub fn contains(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        record_id: &str,
    ) -> Result<bool> {
        snapshot.contains_key(
            KeyspaceName::CatalogRecords,
            &record_key(source_id, record_id)?,
        )
    }

    pub fn delete(&self, source_id: &str, record_id: &str, mode: PersistMode) -> Result<bool> {
        let mut deleted = false;
        self.source_store
            .database()
            .write_transaction(mode, |snapshot| {
                let key = record_key(source_id, record_id)?;
                let Some(previous) = self.read_record(snapshot, &key, source_id, record_id)? else {
                    return Ok(Vec::new());
                };
                let mut actions = Vec::with_capacity(8);
                if previous.entry_type == CatalogEntryType::Directory {
                    self.index_children_as_orphans(snapshot, source_id, record_id, &mut actions)?;
                }
                actions.push(WriteAction::Delete {
                    keyspace: KeyspaceName::CatalogRecords,
                    key: key.clone(),
                });
                self.index_deletes(&mut actions, &previous)?;
                let mut browse_deltas = browse_counts::Deltas::new();
                browse_counts::adjust(&mut browse_deltas, &previous, -1)?;
                browse_counts::append(snapshot, &mut actions, browse_deltas)?;
                let mut deltas = crate::record_metrics::CountDeltas::new();
                crate::record_metrics::adjust(&mut deltas, "catalog", source_id, -1)?;
                if previous.entry_type == CatalogEntryType::File {
                    crate::record_metrics::adjust(&mut deltas, "catalog.files", source_id, -1)?;
                }
                crate::record_metrics::append(snapshot, &mut actions, deltas)?;
                crate::record_metrics::advance(snapshot, &mut actions, "catalog")?;
                actions.push(WriteAction::Put {
                    keyspace: KeyspaceName::Tombstones,
                    key: tombstone_key(source_id, record_id)?,
                    value: key,
                });
                deleted = true;
                Ok(actions)
            })?;
        Ok(deleted)
    }

    pub fn list_by_parent(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        parent_id: Option<&str>,
        cursor: Option<&[u8]>,
        direction: ScanDirection,
        limit: usize,
    ) -> Result<CatalogPage> {
        let parent = parent_id.unwrap_or(ROOT_PARENT);
        let prefix = encode_key(
            PARENT_FAMILY,
            &[
                KeyPart::Text(source_id.to_owned()),
                KeyPart::Text(parent.to_owned()),
            ],
        )?;
        self.page_from_index(snapshot, &prefix, cursor, direction, limit)
    }

    pub fn list_orphan_directories(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        cursor: Option<&[u8]>,
        direction: ScanDirection,
        limit: usize,
    ) -> Result<CatalogPage> {
        let prefix = encode_key(ORPHAN_FAMILY, &[KeyPart::Text(source_id.to_owned())])?;
        self.page_from_index(snapshot, &prefix, cursor, direction, limit)
    }

    pub fn list_root_directories(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        cursor: Option<&[u8]>,
        direction: ScanDirection,
        limit: usize,
    ) -> Result<CatalogPage> {
        if limit == 0 {
            return Ok(CatalogPage {
                records: Vec::new(),
                next_cursor: None,
            });
        }
        let prefix = encode_key(ROOT_DIRECTORY_FAMILY, &[KeyPart::Text(source_id.into())])?;
        self.page_from_index(snapshot, &prefix, cursor, direction, limit)
    }

    pub fn list_all_bounded(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        cursor: Option<&[u8]>,
        direction: ScanDirection,
        limit: usize,
        max_bytes: usize,
    ) -> Result<CatalogPage> {
        let prefix = encode_key(RECORD_FAMILY, &[KeyPart::Text(source_id.to_owned())])?;
        let mut page = snapshot.keyset_bounded(
            KeyspaceName::CatalogRecords,
            &prefix,
            cursor,
            direction,
            limit,
            max_bytes,
        )?;
        if let Some(next) = &page.next_cursor {
            if snapshot
                .keyset(
                    KeyspaceName::CatalogRecords,
                    &prefix,
                    Some(next),
                    direction,
                    1,
                )?
                .is_empty()
            {
                page.next_cursor = None;
            }
        }
        let records = page
            .entries
            .into_iter()
            .map(|entry| decode_record(VersionedEnvelope::decode(&entry.value)?))
            .collect::<Result<Vec<_>>>()?;
        Ok(CatalogPage {
            records,
            next_cursor: page.next_cursor,
        })
    }

    pub fn list_all(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        cursor: Option<&[u8]>,
        direction: ScanDirection,
        limit: usize,
    ) -> Result<CatalogPage> {
        if limit == 0 {
            return Ok(CatalogPage {
                records: Vec::new(),
                next_cursor: None,
            });
        }
        let prefix = encode_key(RECORD_FAMILY, &[KeyPart::Text(source_id.to_owned())])?;
        let entries = snapshot.keyset(
            KeyspaceName::CatalogRecords,
            &prefix,
            cursor,
            direction,
            limit.saturating_add(1),
        )?;
        let has_more = entries.len() > limit;
        let entries = entries.into_iter().take(limit).collect::<Vec<_>>();
        let next_cursor = has_more
            .then(|| entries.last().map(|entry| entry.key.clone()))
            .flatten();
        let records = entries
            .into_iter()
            .map(|entry| decode_record(VersionedEnvelope::decode(&entry.value)?))
            .collect::<Result<Vec<_>>>()?;
        Ok(CatalogPage {
            records,
            next_cursor,
        })
    }

    pub fn find_by_path(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        path: &str,
        cursor: Option<&[u8]>,
        direction: ScanDirection,
        limit: usize,
    ) -> Result<CatalogPage> {
        let prefix = encode_key(
            PATH_FAMILY,
            &[
                KeyPart::Text(source_id.to_owned()),
                KeyPart::Text(path.to_owned()),
            ],
        )?;
        self.page_from_index(snapshot, &prefix, cursor, direction, limit)
    }

    pub fn find_by_hash(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        hash_sha256: &str,
        cursor: Option<&[u8]>,
        direction: ScanDirection,
        limit: usize,
    ) -> Result<CatalogPage> {
        let prefix = encode_key(
            HASH_FAMILY,
            &[
                KeyPart::Text(source_id.to_owned()),
                KeyPart::Text(hash_sha256.to_owned()),
            ],
        )?;
        self.page_from_index(snapshot, &prefix, cursor, direction, limit)
    }

    fn page_from_index(
        &self,
        snapshot: &SourceReadSnapshot,
        prefix: &[u8],
        cursor: Option<&[u8]>,
        direction: ScanDirection,
        limit: usize,
    ) -> Result<CatalogPage> {
        if limit == 0 {
            return Ok(CatalogPage {
                records: Vec::new(),
                next_cursor: None,
            });
        }
        let entries = snapshot.keyset(
            KeyspaceName::CatalogIndexes,
            prefix,
            cursor,
            direction,
            limit.saturating_add(1),
        )?;
        let has_more = entries.len() > limit;
        let entries = entries.into_iter().take(limit).collect::<Vec<_>>();
        let mut records = Vec::with_capacity(entries.len());
        for entry in &entries {
            let envelope = self
                .source_store
                .read_envelope(snapshot, KeyspaceName::CatalogRecords, &entry.value)?
                .ok_or(FjallStorageError::CatalogIndexCorrupt)?;
            records.push(decode_record(envelope)?);
        }
        let next_cursor = has_more
            .then(|| entries.last().map(|entry| entry.key.clone()))
            .flatten();
        Ok(CatalogPage {
            records,
            next_cursor,
        })
    }

    fn read_record(
        &self,
        snapshot: &SourceReadSnapshot,
        key: &[u8],
        source_id: &str,
        record_id: &str,
    ) -> Result<Option<FileEntryRecord>> {
        let Some(envelope) =
            self.source_store
                .read_envelope(snapshot, KeyspaceName::CatalogRecords, key)?
        else {
            return Ok(None);
        };
        if envelope.record_kind != RECORD_KIND
            || envelope.record_id != record_id
            || envelope.source_id != source_id
        {
            return Err(FjallStorageError::CatalogRecordIdentityMismatch);
        }
        Ok(Some(decode_record(envelope)?))
    }

    fn index_writes(actions: &mut Vec<WriteAction>, record: &FileEntryRecord) -> Result<()> {
        browse_keys::write_indexes(actions, record, false)?;
        let record_key = record_key(&record.data_source_id, &record.id)?;
        actions.push(index_write(
            id_feed::key(&record.data_source_id, &record.id)?,
            record_key.clone(),
        ));
        actions.push(index_write(parent_key(record)?, record_key.clone()));
        if record.entry_type == CatalogEntryType::Directory {
            actions.push(index_write(directory_key(record)?, record_key.clone()));
            if record.parent_id.is_none() {
                actions.push(index_write(root_directory_key(record)?, record_key.clone()));
            }
        }
        actions.push(index_write(path_key(record)?, record_key.clone()));
        actions.push(index_write(path_lookup::key(record)?, record_key.clone()));
        for key in fact_lookup::keys(record)? {
            actions.push(index_write(key, record_key.clone()));
        }
        if record.entry_type == CatalogEntryType::File {
            actions.push(index_write(file_feed::key(record)?, record_key.clone()));
        }
        if record
            .hash_sha256
            .as_deref()
            .is_some_and(|hash| !hash.is_empty())
        {
            actions.push(index_write(hash_key(record)?, record_key));
        }
        Ok(())
    }

    fn index_deletes(
        &self,
        actions: &mut Vec<WriteAction>,
        record: &FileEntryRecord,
    ) -> Result<()> {
        browse_keys::write_indexes(actions, record, true)?;
        actions.push(WriteAction::Delete {
            keyspace: KeyspaceName::CatalogIndexes,
            key: id_feed::key(&record.data_source_id, &record.id)?,
        });
        actions.push(WriteAction::Delete {
            keyspace: KeyspaceName::CatalogIndexes,
            key: parent_key(record)?,
        });
        if record.entry_type == CatalogEntryType::Directory {
            actions.push(WriteAction::Delete {
                keyspace: KeyspaceName::CatalogIndexes,
                key: directory_key(record)?,
            });
            if record.parent_id.is_none() {
                actions.push(WriteAction::Delete {
                    keyspace: KeyspaceName::CatalogIndexes,
                    key: root_directory_key(record)?,
                });
            }
        }
        actions.push(WriteAction::Delete {
            keyspace: KeyspaceName::CatalogIndexes,
            key: path_key(record)?,
        });
        actions.push(WriteAction::Delete {
            keyspace: KeyspaceName::CatalogIndexes,
            key: path_lookup::key(record)?,
        });
        for key in fact_lookup::keys(record)? {
            actions.push(WriteAction::Delete {
                keyspace: KeyspaceName::CatalogIndexes,
                key,
            });
        }
        if record.entry_type == CatalogEntryType::File {
            actions.push(WriteAction::Delete {
                keyspace: KeyspaceName::CatalogIndexes,
                key: file_feed::key(record)?,
            });
        }
        if record.parent_id.is_some() {
            actions.push(WriteAction::Delete {
                keyspace: KeyspaceName::CatalogIndexes,
                key: orphan_key(record)?,
            });
        }
        if record
            .hash_sha256
            .as_deref()
            .is_some_and(|hash| !hash.is_empty())
        {
            actions.push(WriteAction::Delete {
                keyspace: KeyspaceName::CatalogIndexes,
                key: hash_key(record)?,
            });
        }
        Ok(())
    }
}
