use super::{NtfsStagingRepo, StagingReadAccess};
use crate::detail::file_record;
use crate::runtime::open_store_for_write;
use crate::SourceWriteAccess;
use persistence_fjall::{
    CatalogEntryType, CatalogRecordStore, CatalogWriteSession, FileEntryRecord, ScanDirection,
};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::Row;
use std::sync::atomic::{AtomicBool, Ordering};

const PAGE_SIZE: usize = 512;

pub struct CatalogMerge {
    catalog: CatalogRecordStore,
    source_id: String,
    session: Option<CatalogWriteSession>,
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
        })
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
        let source_id = self.source_id.as_str();
        let partition = u32::try_from(partition)
            .map_err(|_| DbError::System("partition index exceeds Fjall range".into()))?;
        validate_staging(staging, source_id, partition)?;
        let staging = super::session::read_conn(staging);
        let root = partition_root(&self.catalog, source_id, partition, partition_name)?;
        let transaction = staging.unchecked_transaction()?;
        let mut statement = transaction.prepare(include_str!("catalog_staging.sql"))?;
        let mut rows = statement.query([&root.id])?;
        let mut root_record = Some(root.clone());
        let mut emitted_groups = std::collections::HashSet::new();
        let mut merged = 0;
        let mut producer_error = None;
        let session = match &mut self.session {
            Some(session) => session,
            slot @ None => slot.insert(self.catalog.begin_write(source_id).map_err(storage_error)?),
        };
        let outcome = session.append(cancel, || {
            let result = (|| -> DbResult<_> {
                let mut batch = Vec::with_capacity(PAGE_SIZE);
                if let Some(root) = root_record.take() {
                    batch.push(root);
                }
                while batch.len() < PAGE_SIZE {
                    let Some(row) = rows.next()? else {
                        break;
                    };
                    persistence_sqlite::read_operation::ensure_active()?;
                    let mut record = record(row, source_id, partition)?;
                    if let Some(group) = orphan_group(&record, &root.id) {
                        if emitted_groups.insert(group.key) {
                            batch.push(group_record(source_id, partition, &root.id, group));
                        }
                        record.parent_id = Some(group_id(source_id, partition, group.key));
                    }
                    batch.push(record);
                    merged += 1;
                }
                Ok((!batch.is_empty()).then_some(batch))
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
        Ok(merged)
    }

    pub fn finish(self, cancel: &AtomicBool) -> DbResult<()> {
        if let Some(session) = self.session {
            session.finish(cancel).map_err(storage_error)?;
        }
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
    if NtfsStagingRepo::is_numeric(staging)? {
        if NtfsStagingRepo::meta(staging, "source_id")?.as_deref() != Some(source)
            || NtfsStagingRepo::meta(staging, "partition")?.as_deref()
                != Some(partition.to_string().as_str())
        {
            return Err(DbError::System("numeric staging identity mismatch".into()));
        }
        NtfsStagingRepo::validate_paths(staging)?;
    }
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
