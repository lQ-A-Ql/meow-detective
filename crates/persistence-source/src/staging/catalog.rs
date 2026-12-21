use super::StagingReadAccess;
use crate::detail::file_record;
use crate::runtime::open_store_for_write;
use crate::SourceWriteAccess;
use persistence_fjall::{
    CatalogEntryType, CatalogRecordStore, CatalogWriteSession, FileEntryRecord, ScanDirection,
};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::Row;
use std::sync::atomic::{AtomicBool, Ordering};

mod partition_replace;

const PAGE_SIZE: usize = 512;
type InputHold = Box<dyn Send + Sync>;
type ReserveInput = dyn Fn(usize) -> std::io::Result<Option<InputHold>> + 'static;

pub struct CatalogMerge {
    catalog: CatalogRecordStore,
    source_id: String,
    session: Option<CatalogWriteSession>,
    reserve_input: Box<ReserveInput>,
    initial: bool,
}

impl CatalogMerge {
    pub fn new(main: &(impl SourceWriteAccess + ?Sized), source_id: &str) -> DbResult<Self> {
        let owner = crate::control::identity::source_id(main)?
            .ok_or_else(|| DbError::System("source identity is missing".into()))?;
        if owner != source_id {
            return Err(DbError::System(
                "catalog staging source identity mismatch".into(),
            ));
        }
        let store = open_store_for_write(main)?
            .ok_or_else(|| DbError::System("source detail storage is missing".into()))?;
        Ok(Self {
            catalog: CatalogRecordStore::from_source_store((*store).clone()),
            source_id: source_id.to_owned(),
            session: None,
            reserve_input: Box::new(|_| Ok(None)),
            initial: false,
        })
    }

    pub fn with_input_reservation(
        mut self,
        reserve: impl Fn(usize) -> std::io::Result<Option<InputHold>> + 'static,
    ) -> Self {
        self.reserve_input = Box::new(reserve);
        self
    }

    pub fn initial_build(mut self) -> Self {
        self.initial = true;
        self
    }

    fn start(&mut self) -> DbResult<&mut CatalogWriteSession> {
        match &mut self.session {
            Some(session) => Ok(session),
            slot @ None => {
                let opened = if self.initial {
                    self.catalog.begin_initial_catalog(&self.source_id)
                } else {
                    self.catalog.begin_write(&self.source_id)
                };
                Ok(slot.insert(opened.map_err(storage_error)?))
            }
        }
    }

    pub fn append_ntfs(
        &mut self,
        partition: u32,
        name: &str,
        cancel: &AtomicBool,
        mut next: impl FnMut(&str) -> DbResult<Option<(Vec<FileEntryRecord>, InputHold)>>,
    ) -> DbResult<u64> {
        if cancel.load(Ordering::Acquire) {
            return Err(DbError::ReadCancelled);
        }
        let root = partition_root(&self.catalog, &self.source_id, partition, name)?;
        let root_id = root.id.clone();
        let mut groups = std::collections::HashSet::new();
        let mut merged = 0;
        let mut error = None;
        let session = self.start()?;
        let result = session.append_partition(root, true, cancel, || {
            let Some((mut records, hold)) = next(&root_id).map_err(|cause| {
                error = Some(cause);
                persistence_fjall::FjallStorageError::Cancelled
            })?
            else {
                return Ok(None);
            };
            merged += records.len() as u64;
            group_orphans(&mut records, partition, &root_id, &mut groups);
            Ok(Some((records, hold)))
        });
        if let Some(error) = error {
            return Err(error);
        }
        result.map_err(storage_error)?;
        Ok(merged)
    }

    pub fn append_partition(
        &mut self,
        staging: &(impl StagingReadAccess + ?Sized),
        partition: usize,
        partition_name: &str,
        cancel: &AtomicBool,
    ) -> DbResult<u64> {
        if cancel.load(Ordering::Acquire) {
            return Err(DbError::ReadCancelled);
        }
        let source = self.source_id.clone();
        let source_id = source.as_str();
        let partition = u32::try_from(partition)
            .map_err(|_| DbError::System("partition index exceeds Fjall range".into()))?;
        validate_staging(staging, source_id, partition)?;
        let staging = super::session::read_conn(staging);
        let root = partition_root(&self.catalog, source_id, partition, partition_name)?;
        let transaction = staging.unchecked_transaction()?;
        let mut statement = transaction.prepare(include_str!("catalog_staging.sql"))?;
        let mut rows = statement.query([&root.id])?;
        let root_id = root.id.clone();
        let mut emitted_groups = std::collections::HashSet::new();
        let mut merged = 0;
        let mut producer_error = None;
        self.start()?;
        let session = self.session.as_mut().expect("catalog session started");
        let outcome = session.append_partition(root, false, cancel, || {
            let result = (|| -> DbResult<_> {
                let mut memory = InputReservation::new(self.reserve_input.as_ref());
                memory.grow((PAGE_SIZE + 1) * 4 * std::mem::size_of::<FileEntryRecord>())?;
                let mut batch = Vec::with_capacity(PAGE_SIZE + 1);
                while batch.len() < PAGE_SIZE {
                    let Some(row) = rows.next()? else {
                        break;
                    };
                    persistence_sqlite::ensure_active()?;
                    // Charge actual SQLite values before copying them into Rust
                    // records, including transient mapping and encoded key copies.
                    let payload = (0..20).try_fold(0usize, |bytes, column| {
                        let len = match row.get_ref(column)? {
                            rusqlite::types::ValueRef::Text(v)
                            | rusqlite::types::ValueRef::Blob(v) => v.len(),
                            _ => 0,
                        };
                        Ok::<_, rusqlite::Error>(bytes.saturating_add(len))
                    })?;
                    memory.grow(payload.saturating_mul(5))?;
                    let mut record = record(row, source_id, partition)?;
                    if let Some(group) = orphan_group(&record, &root_id) {
                        if emitted_groups.insert(group.key) {
                            batch.push(group_record(source_id, partition, &root_id, group));
                        }
                        record.parent_id = Some(group_id(source_id, partition, group.key));
                    }
                    batch.push(record);
                    merged += 1;
                }
                Ok((!batch.is_empty()).then(|| (batch, Box::new(memory.holds) as InputHold)))
            })();
            match result {
                Ok(batch) => Ok(batch),
                Err(error) => {
                    producer_error = Some(error);
                    Err(persistence_fjall::FjallStorageError::Cancelled)
                }
            }
        });
        if let Some(error) = producer_error {
            return Err(error);
        }
        outcome.map_err(storage_error)?;
        if self.initial {
            self.check_directories(&transaction, cancel)?;
        }
        Ok(merged)
    }

    fn check_directories(
        &self,
        transaction: &rusqlite::Transaction<'_>,
        cancel: &AtomicBool,
    ) -> DbResult<()> {
        let session = self.session.as_ref().expect("catalog session started");
        let mut dirs = transaction.prepare(
            "SELECT id FROM file_entries WHERE entry_type='directory' AND parent_id IS NOT NULL",
        )?;
        let mut rows = dirs.query([])?;
        let snapshot = self.catalog.read_snapshot();
        let mut batch = Vec::new();
        while let Some(row) = rows.next()? {
            persistence_sqlite::ensure_active()?;
            if cancel.load(Ordering::Acquire) {
                return Err(DbError::ReadCancelled);
            }
            let id: String = row.get(0)?;
            if let Some(dir) = self
                .catalog
                .get(&snapshot, &self.source_id, &id)
                .map_err(storage_error)?
            {
                batch.push(dir);
            }
            if batch.len() == PAGE_SIZE {
                session
                    .check_directory_parents(&batch)
                    .map_err(storage_error)?;
                batch.clear();
            }
        }
        session
            .check_directory_parents(&batch)
            .map_err(storage_error)
    }

    pub fn finish(self, cancel: &AtomicBool) -> DbResult<()> {
        if let Some(session) = self.session {
            session.finish(cancel).map_err(storage_error)?;
        }
        Ok(())
    }
}

struct InputReservation<'a> {
    reserve: &'a ReserveInput,
    remaining: usize,
    holds: Vec<InputHold>,
}

impl<'a> InputReservation<'a> {
    fn new(reserve: &'a ReserveInput) -> Self {
        Self {
            reserve,
            remaining: 0,
            holds: Vec::new(),
        }
    }

    fn grow(&mut self, bytes: usize) -> std::io::Result<()> {
        if bytes > self.remaining {
            let missing = bytes - self.remaining;
            let preferred = missing.max(64 * 1024);
            match (self.reserve)(preferred) {
                Ok(hold) => {
                    self.holds.extend(hold);
                    self.remaining += preferred;
                }
                Err(error)
                    if preferred != missing
                        && matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::OutOfMemory
                        ) =>
                {
                    self.holds.extend((self.reserve)(missing)?);
                    self.remaining += missing;
                }
                Err(error) => return Err(error),
            }
        }
        self.remaining -= bytes;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct OrphanGroup {
    key: &'static str,
    name: &'static str,
    path: &'static str,
}

const DELETED_ORPHANS: OrphanGroup = OrphanGroup {
    key: "deleted",
    name: "$DeletedOrphans",
    path: "/$DeletedOrphans",
};
const UNRESOLVED: OrphanGroup = OrphanGroup {
    key: "unresolved",
    name: "$Unresolved",
    path: "/$Unresolved",
};

fn group_orphans(
    records: &mut Vec<FileEntryRecord>,
    partition: u32,
    root_id: &str,
    groups: &mut std::collections::HashSet<&'static str>,
) {
    let mut extra = Vec::new();
    for record in records.iter_mut() {
        if let Some(group) = orphan_group(record, root_id) {
            let source = &record.data_source_id;
            if groups.insert(group.key) {
                extra.push(group_record(source, partition, root_id, group));
            }
            record.parent_id = Some(group_id(source, partition, group.key));
        }
    }
    records.extend(extra);
}

fn orphan_group(record: &FileEntryRecord, root_id: &str) -> Option<OrphanGroup> {
    if record.parent_id.as_deref() != Some(root_id) {
        return None;
    }
    let path = record.path.replace('\\', "/");
    for group in [DELETED_ORPHANS, UNRESOLVED] {
        if let Some(remainder) = path.strip_prefix(&format!("{}/", group.path)) {
            if !remainder.is_empty() && !remainder.contains('/') {
                return Some(group);
            }
        }
    }
    None
}

fn group_id(source: &str, partition: u32, kind: &str) -> String {
    format!("orphan-group:{source}:{partition}:{kind}")
}

fn group_record(
    source: &str,
    partition: u32,
    root_id: &str,
    group: OrphanGroup,
) -> FileEntryRecord {
    FileEntryRecord {
        id: group_id(source, partition, group.key),
        parent_id: Some(root_id.to_owned()),
        data_source_id: source.to_owned(),
        path: group.path.to_owned(),
        name: group.name.to_owned(),
        entry_type: CatalogEntryType::Directory,
        size: None,
        ext: None,
        deleted: false,
        hidden: true,
        system: true,
        read_only: false,
        archive: false,
        encrypted: Some(false),
        created: None,
        modified: None,
        accessed: None,
        changed: None,
        hash_sha256: None,
        partition_index: Some(partition),
        unix_mode: None,
    }
}

fn validate_staging(
    staging: &(impl StagingReadAccess + ?Sized),
    source: &str,
    partition: u32,
) -> DbResult<()> {
    let foreign: bool = super::session::read_conn(staging).query_row(
        "SELECT EXISTS(SELECT 1 FROM file_entries WHERE data_source_id <> ?1
         OR (partition_index IS NOT NULL AND partition_index <> ?2))",
        rusqlite::params![source, partition],
        |row| row.get(0),
    )?;
    if foreign {
        return Err(DbError::System(
            "staging rows contain a different source or partition".into(),
        ));
    }
    Ok(())
}

fn partition_root(
    repository: &CatalogRecordStore,
    source: &str,
    partition: u32,
    name: &str,
) -> DbResult<FileEntryRecord> {
    let snapshot = repository.read_snapshot();
    let mut cursor = None;
    let mut root = None;
    loop {
        let page = repository
            .list_by_parent(
                &snapshot,
                source,
                None,
                cursor.as_deref(),
                ScanDirection::Forward,
                PAGE_SIZE,
            )
            .map_err(storage_error)?;
        for record in page.records {
            if record.partition_index == Some(partition) {
                if root.is_some() {
                    return Err(DbError::System(
                        "partition has multiple catalog roots".into(),
                    ));
                }
                root = Some(record);
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let mut root = root.unwrap_or_else(|| FileEntryRecord {
        id: format!("partition-root:{source}:{partition}"),
        parent_id: None,
        data_source_id: source.into(),
        path: String::new(),
        name: name.into(),
        entry_type: CatalogEntryType::Directory,
        size: None,
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        read_only: false,
        archive: false,
        encrypted: Some(false),
        created: None,
        modified: None,
        accessed: None,
        changed: None,
        hash_sha256: None,
        partition_index: Some(partition),
        unix_mode: None,
    });
    root.path.clear();
    root.name = name.into();
    Ok(root)
}

fn record(row: &Row<'_>, source: &str, partition: u32) -> DbResult<FileEntryRecord> {
    let entry = crate::repositories::file_repo::mapping::row_to_file_entry(row)?;
    if entry.data_source_id.0 != source {
        return Err(DbError::System(
            "staging row source identity mismatch".into(),
        ));
    }
    let mut record = file_record(&entry);
    record.encrypted = row.get::<_, Option<i64>>(16)?.map(|value| value != 0);
    record.partition_index = Some(partition);
    Ok(record)
}

fn storage_error(error: persistence_fjall::FjallStorageError) -> DbError {
    match error {
        persistence_fjall::FjallStorageError::Cancelled => DbError::ReadCancelled,
        error => DbError::System(error.to_string()),
    }
}
