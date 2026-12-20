use super::{
    orphan_key, record_key, tombstone_key, CatalogEntryType, CatalogRecordStore, FileEntryRecord,
};
use crate::{
    record_metrics, FjallStorageError, KeyspaceName, NativeWriteReport, PersistMode, Result,
    ScanDirection, SourceReadSnapshot, SourceWriteSession, VersionedEnvelope, WriteAction,
};
use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    sync::atomic::AtomicBool,
};

pub struct CatalogWriteSession {
    catalog: CatalogRecordStore,
    source: String,
    session: SourceWriteSession,
    fresh: Option<super::fresh::FreshCatalog>,
}

pub(super) type AdmittedCatalogBatch = (Vec<FileEntryRecord>, Box<dyn Send + Sync>);

impl CatalogRecordStore {
    pub fn begin_write(&self, source: &str) -> Result<CatalogWriteSession> {
        self.begin_catalog_write(source, false)
    }

    pub fn begin_initial_catalog(&self, source: &str) -> Result<CatalogWriteSession> {
        self.begin_catalog_write(source, true)
    }

    fn begin_catalog_write(&self, source: &str, initial: bool) -> Result<CatalogWriteSession> {
        let marker = super::browse_counts::marker(source)?;
        let (session, fresh) = self.source_store.database().begin_catalog_session(|| {
            initial
                .then(|| super::fresh::FreshCatalog::new(self, source))
                .transpose()
        })?;
        session.write_transaction(PersistMode::Buffer, |_| {
            Ok(vec![WriteAction::Delete {
                keyspace: KeyspaceName::Meta,
                key: marker,
            }])
        })?;
        Ok(CatalogWriteSession {
            catalog: self.clone(),
            source: source.to_owned(),
            session,
            fresh,
        })
    }

    pub fn upsert_parallel(
        &self,
        source: &str,
        cancel: &AtomicBool,
        producer: impl FnMut() -> Result<Option<Vec<FileEntryRecord>>>,
    ) -> Result<NativeWriteReport> {
        crate::source_store::ensure_not_cancelled(cancel)?;
        let session = self.begin_write(source)?;
        session.append(cancel, producer)?;
        session.finish(cancel)
    }

    pub(super) fn parallel_actions(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        records: Vec<FileEntryRecord>,
    ) -> Result<Vec<WriteAction>> {
        let records = records
            .into_iter()
            .map(|record| (record.id.clone(), record))
            .collect::<BTreeMap<_, _>>();
        let mut actions = Vec::new();
        for (id, record) in records {
            if record.data_source_id != source || id.is_empty() || record.name.is_empty() {
                return Err(FjallStorageError::CatalogRecordIdentityMismatch);
            }
            if let Some(previous) = self.get(snapshot, source, &id)? {
                if previous.partition_index != record.partition_index {
                    return Err(FjallStorageError::CatalogRecordIdentityMismatch);
                }
                if previous == record {
                    continue;
                }
                self.index_deletes(&mut actions, &previous)?;
            }
            Self::put_record(&mut actions, &record)?;
            actions.push(WriteAction::Delete {
                keyspace: KeyspaceName::Tombstones,
                key: tombstone_key(source, &id)?,
            });
        }
        Ok(actions)
    }

    pub(super) fn put_record(
        actions: &mut Vec<WriteAction>,
        record: &FileEntryRecord,
    ) -> Result<()> {
        actions.push(WriteAction::Put {
            keyspace: KeyspaceName::CatalogRecords,
            key: record_key(&record.data_source_id, &record.id)?,
            value: VersionedEnvelope::from_serializable(
                super::RECORD_KIND,
                super::SCHEMA_VERSION,
                &record.id,
                &record.data_source_id,
                1,
                record,
            )?
            .encode()?,
        });
        Self::index_writes(actions, record)
    }

    fn rebuild_parallel_metrics(
        &self,
        session: &mut SourceWriteSession,
        source: &str,
        cancel: &AtomicBool,
    ) -> Result<()> {
        self.clear_browse_counts(session, source, cancel)?;
        let snapshot = self.read_snapshot();
        let mut cursor = None;
        let mut count = 0u64;
        let mut files = 0u64;
        loop {
            crate::source_store::ensure_not_cancelled(cancel)?;
            let page = self.list_all(
                &snapshot,
                source,
                cursor.as_deref(),
                ScanDirection::Forward,
                512,
            )?;
            let mut actions = Vec::new();
            let mut browse_deltas = super::browse_counts::Deltas::new();
            for record in page.records {
                super::browse_counts::adjust(&mut browse_deltas, &record, 1)?;
                count += 1;
                if record.entry_type == CatalogEntryType::File {
                    files += 1;
                }
                if record.entry_type == CatalogEntryType::Directory {
                    let missing = match record.parent_id.as_deref() {
                        Some(parent) => {
                            parent == record.id || self.get(&snapshot, source, parent)?.is_none()
                        }
                        None => false,
                    };
                    let key = orphan_key(&record)?;
                    actions.push(if missing {
                        WriteAction::Put {
                            keyspace: KeyspaceName::CatalogIndexes,
                            key,
                            value: record_key(source, &record.id)?,
                        }
                    } else {
                        WriteAction::Delete {
                            keyspace: KeyspaceName::CatalogIndexes,
                            key,
                        }
                    });
                }
            }
            session.write_transaction(PersistMode::Buffer, |latest| {
                super::browse_counts::append(latest, &mut actions, browse_deltas)?;
                Ok(actions)
            })?;
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        drop(snapshot);
        crate::source_store::ensure_not_cancelled(cancel)?;
        session.write_transaction(PersistMode::Buffer, |snapshot| {
            let mut actions = Vec::new();
            for (domain, next) in [("catalog", count), ("catalog.files", files)] {
                let old = record_metrics::count(snapshot, domain, Some(source))?;
                let total = record_metrics::count(snapshot, domain, None)?
                    .checked_sub(old)
                    .and_then(|total| total.checked_add(next))
                    .ok_or_else(|| {
                        FjallStorageError::InvalidEnvelope("catalog count overflow".into())
                    })?;
                record_metrics::set(&mut actions, domain, None, total)?;
                record_metrics::set(&mut actions, domain, Some(source), next)?;
            }
            record_metrics::advance(snapshot, &mut actions, "catalog")?;
            super::browse_counts::mark(&mut actions, source)?;
            super::path_lookup::mark(&mut actions, source)?;
            Ok(actions)
        })?;
        Ok(())
    }

    fn clear_browse_counts(
        &self,
        session: &mut SourceWriteSession,
        source: &str,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let prefix = super::browse_counts::source_prefix(source)?;
        loop {
            crate::source_store::ensure_not_cancelled(cancel)?;
            let snapshot = self.read_snapshot();
            let entries = snapshot.keyset(
                KeyspaceName::Meta,
                &prefix,
                None,
                ScanDirection::Forward,
                512,
            )?;
            if entries.is_empty() {
                return Ok(());
            }
            let actions = entries
                .into_iter()
                .map(|entry| WriteAction::Delete {
                    keyspace: KeyspaceName::Meta,
                    key: entry.key,
                })
                .collect::<Vec<_>>();
            session.write_transaction(PersistMode::Buffer, |_| Ok(actions))?;
        }
    }
}

impl CatalogWriteSession {
    pub fn append(
        &self,
        cancel: &AtomicBool,
        producer: impl FnMut() -> Result<Option<Vec<FileEntryRecord>>>,
    ) -> Result<()> {
        if self.fresh.is_some() {
            return Err(FjallStorageError::CatalogRecordIdentityMismatch);
        }
        self.session.run(
            cancel,
            producer,
            |record| {
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                record.id.hash(&mut hash);
                hash.finish()
            },
            |handle, records| {
                self.catalog
                    .parallel_actions(&handle.read_snapshot(), &self.source, records)
            },
        )
    }

    /// Keep a producer's row allocation alive and admitted through the encoder.
    pub fn append_with_input_holds(
        &self,
        cancel: &AtomicBool,
        mut producer: impl FnMut() -> Result<Option<AdmittedCatalogBatch>>,
    ) -> Result<()> {
        if self.fresh.is_some() {
            return Err(FjallStorageError::CatalogRecordIdentityMismatch);
        }
        self.session.run(
            cancel,
            || {
                producer().map(|batch| {
                    batch.map(|(records, hold)| {
                        let hold: std::sync::Arc<dyn Send + Sync> = hold.into();
                        records
                            .into_iter()
                            .map(|record| AdmittedRecord {
                                record,
                                hold: hold.clone(),
                            })
                            .collect()
                    })
                })
            },
            |entry| {
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                entry.record.id.hash(&mut hash);
                hash.finish()
            },
            |handle, records| {
                let (records, holds): (Vec<_>, Vec<_>) = records
                    .into_iter()
                    .map(|entry| (entry.record, entry.hold))
                    .unzip();
                let encoded =
                    self.catalog
                        .parallel_actions(&handle.read_snapshot(), &self.source, records);
                drop(holds);
                encoded
            },
        )
    }

    pub fn append_partition(
        &mut self,
        root: FileEntryRecord,
        ordered_mft: bool,
        cancel: &AtomicBool,
        mut producer: impl FnMut() -> Result<Option<AdmittedCatalogBatch>>,
    ) -> Result<()> {
        if let Some(fresh) = &mut self.fresh {
            return fresh
                .append(&self.session, root, ordered_mft, cancel, producer)
                .inspect_err(|_| self.session.fail());
        }
        let mut first = Some(root);
        self.append_with_input_holds(cancel, || match first.take() {
            Some(root) => Ok(Some((vec![root], Box::new(())))),
            None => producer(),
        })
    }

    pub fn check_directory_parents(&self, directories: &[FileEntryRecord]) -> Result<()> {
        if let Some(fresh) = &self.fresh {
            fresh.check_parents(&self.session, directories)?;
        }
        Ok(())
    }

    pub fn finish(mut self, cancel: &AtomicBool) -> Result<NativeWriteReport> {
        if let Some(fresh) = self.fresh {
            fresh.finish(&self.session, cancel)?;
        } else {
            self.catalog
                .rebuild_parallel_metrics(&mut self.session, &self.source, cancel)?;
        }
        self.session.finish()
    }
}

struct AdmittedRecord {
    record: FileEntryRecord,
    hold: std::sync::Arc<dyn Send + Sync>,
}

impl crate::NativeWriteInput for AdmittedRecord {
    fn budget_bytes(&self) -> Result<usize> {
        crate::NativeWriteInput::budget_bytes(&self.record)
    }
}

pub(crate) fn encoded_record_bytes(record: &FileEntryRecord) -> Result<usize> {
    let mut actions = Vec::new();
    CatalogRecordStore::index_writes(&mut actions, record)?;
    let envelope = VersionedEnvelope::from_serializable(
        super::RECORD_KIND,
        super::SCHEMA_VERSION,
        &record.id,
        &record.data_source_id,
        1,
        record,
    )?;
    let mut bytes = envelope.encode()?.len()
        + record_key(&record.data_source_id, &record.id)?.len()
        + tombstone_key(&record.data_source_id, &record.id)?.len();
    for action in actions {
        match action {
            WriteAction::Put { key, value, .. } => bytes += key.len() + value.len(),
            WriteAction::Delete { key, .. } => bytes += key.len(),
        }
    }
    Ok(bytes)
}
