use super::{
    browse_counts, orphan_key, parallel::AdmittedCatalogBatch, path_lookup, record_key,
    CatalogEntryType, CatalogRecordStore, FileEntryRecord,
};
use crate::{
    record_metrics, FjallStorageError, NativeWriteInput, PersistMode, Result, ScanDirection,
    SourceWriteSession,
};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{atomic::AtomicBool, Arc};

const INVALID: FjallStorageError = FjallStorageError::CatalogRecordIdentityMismatch;

pub(super) struct FreshCatalog {
    source: String,
    catalog: CatalogRecordStore,
    roots: HashMap<u32, FileEntryRecord>,
    submitted: HashSet<u32>,
    rows: i64,
    files: i64,
    counts: browse_counts::Deltas,
}

impl FreshCatalog {
    pub(super) fn new(catalog: &CatalogRecordStore, source: &str) -> Result<Self> {
        let snapshot = catalog.read_snapshot();
        let tombstones = crate::encode_key(
            super::TOMBSTONE_FAMILY,
            &[crate::KeyPart::Text(source.to_owned())],
        )?;
        if snapshot.catalog.is_some()
            || !snapshot
                .keyset(
                    crate::KeyspaceName::Tombstones,
                    &tombstones,
                    None,
                    ScanDirection::Forward,
                    1,
                )?
                .is_empty()
        {
            return Err(INVALID);
        }
        let mut roots = HashMap::new();
        let mut cursor = None;
        loop {
            let page = catalog.list_all(
                &snapshot,
                source,
                cursor.as_deref(),
                ScanDirection::Forward,
                128,
            )?;
            for record in page.records {
                let index = record.partition_index.ok_or(INVALID)?;
                if record.entry_type != CatalogEntryType::Directory
                    || record.parent_id.is_some()
                    || !record
                        .path
                        .starts_with(&format!("__partition_placeholder__/{index}/"))
                    || roots.insert(index, record).is_some()
                {
                    return Err(INVALID);
                }
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        if catalog.count(&snapshot, Some(source))? != roots.len() as u64 {
            return Err(INVALID);
        }
        Ok(Self {
            source: source.to_owned(),
            catalog: catalog.clone(),
            roots,
            submitted: HashSet::new(),
            rows: 0,
            files: 0,
            counts: browse_counts::Deltas::new(),
        })
    }

    fn write_root(&mut self, session: &SourceWriteSession, root: FileEntryRecord) -> Result<u32> {
        let index = root.partition_index.ok_or(INVALID)?;
        if root.data_source_id != self.source
            || root.parent_id.is_some()
            || root.entry_type != CatalogEntryType::Directory
            || !root.path.is_empty()
            || !self.submitted.insert(index)
        {
            return Err(INVALID);
        }
        match self.roots.remove(&index) {
            Some(old) if old.id == root.id => browse_counts::adjust(&mut self.counts, &old, -1)?,
            Some(_) => return Err(INVALID),
            None => {
                if self
                    .catalog
                    .contains(&self.catalog.read_snapshot(), &self.source, &root.id)?
                {
                    return Err(INVALID);
                }
                self.rows += 1;
            }
        }
        browse_counts::adjust(&mut self.counts, &root, 1)?;
        session.write_transaction(PersistMode::Buffer, |snapshot| {
            self.catalog
                .parallel_actions(snapshot, &self.source, vec![root])
        })?;
        Ok(index)
    }

    pub(super) fn append(
        &mut self,
        session: &SourceWriteSession,
        root: FileEntryRecord,
        ordered_mft: bool,
        cancel: &AtomicBool,
        mut producer: impl FnMut() -> Result<Option<AdmittedCatalogBatch>>,
    ) -> Result<()> {
        crate::source_store::ensure_not_cancelled(cancel)?;
        let partition = self.write_root(session, root)?;
        let mut order = PartitionOrder::new(&self.source, partition);
        let previous = (!ordered_mft).then(|| self.catalog.read_snapshot());
        session.run_rows(
            cancel,
            || {
                let Some((records, hold)) = producer()? else {
                    return Ok(None);
                };
                let hold: Arc<dyn Send + Sync> = hold.into();
                let mut batch = Vec::with_capacity(records.len());
                for record in records {
                    if record.data_source_id != self.source
                        || record.partition_index != Some(partition)
                        || record.name.is_empty()
                        || record.parent_id.is_none()
                    {
                        return Err(INVALID);
                    }
                    order.accept(&record.id, ordered_mft)?;
                    if let Some(snapshot) = &previous {
                        if self.catalog.contains(snapshot, &self.source, &record.id)? {
                            return Err(INVALID);
                        }
                    }
                    browse_counts::adjust(&mut self.counts, &record, 1)?;
                    self.rows += 1;
                    self.files += i64::from(record.entry_type == CatalogEntryType::File);
                    batch.push(Input {
                        record,
                        _hold: hold.clone(),
                    });
                }
                if self.counts.len() >= 4096 {
                    self.flush_counts(session)?;
                }
                Ok(Some(batch))
            },
            |input| {
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                input.record.id.hash(&mut hash);
                hash.finish()
            },
            |input, actions| CatalogRecordStore::put_record(actions, &input.record),
        )
    }

    pub(super) fn check_parents(
        &self,
        session: &SourceWriteSession,
        directories: &[FileEntryRecord],
    ) -> Result<()> {
        let snapshot = self.catalog.read_snapshot();
        let mut actions = Vec::new();
        for dir in directories {
            let Some(parent) = dir.parent_id.as_deref() else {
                continue;
            };
            if dir.data_source_id != self.source || dir.entry_type != CatalogEntryType::Directory {
                return Err(INVALID);
            }
            if parent == dir.id || !self.catalog.contains(&snapshot, &self.source, parent)? {
                actions.push(super::index_write(
                    orphan_key(dir)?,
                    record_key(&self.source, &dir.id)?,
                ));
            }
        }
        if !actions.is_empty() {
            session.write_transaction(PersistMode::Buffer, |_| Ok(actions))?;
        }
        Ok(())
    }

    fn flush_counts(&mut self, session: &SourceWriteSession) -> Result<()> {
        let deltas = std::mem::take(&mut self.counts);
        session.write_transaction(PersistMode::Buffer, |snapshot| {
            let mut actions = Vec::with_capacity(deltas.len());
            browse_counts::append(snapshot, &mut actions, deltas)?;
            Ok(actions)
        })?;
        Ok(())
    }

    pub(super) fn finish(
        mut self,
        session: &SourceWriteSession,
        cancel: &AtomicBool,
    ) -> Result<()> {
        crate::source_store::ensure_not_cancelled(cancel)?;
        self.flush_counts(session)?;
        session.write_transaction(PersistMode::Buffer, |snapshot| {
            let mut actions = Vec::new();
            let mut deltas = record_metrics::CountDeltas::new();
            record_metrics::adjust(&mut deltas, "catalog", &self.source, self.rows)?;
            record_metrics::adjust(&mut deltas, "catalog.files", &self.source, self.files)?;
            record_metrics::append(snapshot, &mut actions, deltas)?;
            record_metrics::advance(snapshot, &mut actions, "catalog")?;
            browse_counts::mark(&mut actions, &self.source)?;
            path_lookup::mark(&mut actions, &self.source)?;
            Ok(actions)
        })?;
        crate::source_store::ensure_not_cancelled(cancel)
    }
}

struct Input {
    record: FileEntryRecord,
    _hold: Arc<dyn Send + Sync>,
}

impl NativeWriteInput for Input {
    fn budget_bytes(&self) -> Result<usize> {
        Ok(size_of::<Self>() + self.record.heap_bytes())
    }
}

struct PartitionOrder {
    prefix: String,
    groups: String,
    emitted: [bool; 2],
    last: Option<u64>,
    previous_id: String,
}

impl PartitionOrder {
    fn new(source: &str, partition: u32) -> Self {
        Self {
            prefix: format!("mft:{partition}:"),
            groups: format!("orphan-group:{source}:{partition}:"),
            emitted: [false; 2],
            last: None,
            previous_id: String::new(),
        }
    }

    fn accept(&mut self, id: &str, ordered_mft: bool) -> Result<()> {
        if let Some(kind) = id.strip_prefix(&self.groups) {
            let index = match kind {
                "deleted" => 0,
                "unresolved" => 1,
                _ => return Err(INVALID),
            };
            if std::mem::replace(&mut self.emitted[index], true) {
                return Err(INVALID);
            }
        } else if ordered_mft {
            let value = id.strip_prefix(&self.prefix).ok_or(INVALID)?;
            let number = value.parse::<u64>().map_err(|_| INVALID)?;
            if self.last.is_some_and(|last| number <= last) {
                return Err(INVALID);
            }
            self.last = Some(number);
        } else {
            if id <= self.previous_id.as_str() || id.starts_with("mft:") {
                return Err(INVALID);
            }
            id.clone_into(&mut self.previous_id);
        }
        Ok(())
    }
}
