use super::{
    group_orphans, partition_root, storage_error, CatalogMerge, DbError, DbResult, FileEntryRecord,
    InputHold,
};
use persistence_fjall::{CatalogStreamError, PersistMode};
use std::sync::atomic::{AtomicBool, Ordering};

struct Rows {
    records: Vec<FileEntryRecord>,
    _hold: InputHold,
}

impl AsMut<[FileEntryRecord]> for Rows {
    fn as_mut(&mut self) -> &mut [FileEntryRecord] {
        &mut self.records
    }
}

impl CatalogMerge {
    pub fn replace_ntfs_placeholder(
        self,
        partition: u32,
        name: &str,
        cancel: &AtomicBool,
        mut next: impl FnMut(&str) -> DbResult<Option<(Vec<FileEntryRecord>, InputHold)>>,
    ) -> DbResult<()> {
        if cancel.load(Ordering::Acquire) {
            return Err(DbError::ReadCancelled);
        }
        if self.initial || self.session.is_some() {
            return Err(DbError::System(
                "partition replacement requires a separate catalog session".into(),
            ));
        }
        let root = partition_root(&self.catalog, &self.source_id, partition, name)?;
        let original = self
            .catalog
            .get(&self.catalog.read_snapshot(), &self.source_id, &root.id)
            .map_err(storage_error)?
            .ok_or_else(|| DbError::System("missing partition placeholder".into()))?;
        if original.partition_index != Some(partition)
            || original.parent_id.is_some()
            || !original
                .path
                .starts_with(&format!("__partition_placeholder__/{partition}/"))
        {
            return Err(DbError::System("unexpected partition placeholder".into()));
        }
        let mut groups = std::collections::HashSet::new();
        let mut holds = Vec::new();
        let mut remaining = 0usize;
        let reserve = self.reserve_input;
        let result = self.catalog.replace_subtree_streamed(
            &self.source_id,
            &root,
            partition,
            PersistMode::SyncAll,
            move |bytes| {
                if remaining < bytes {
                    let need = (bytes - remaining).max(64 * 1024);
                    holds.extend(reserve(need)?);
                    remaining += need;
                }
                remaining -= bytes;
                Ok(())
            },
            || -> DbResult<Option<Rows>> {
                if cancel.load(Ordering::Acquire) {
                    return Err(DbError::ReadCancelled);
                }
                let Some((mut records, hold)) = next(&root.id)? else {
                    return Ok(None);
                };
                if records.iter().any(|row| {
                    row.partition_index != Some(partition)
                        || row.data_source_id != self.source_id
                        || row.id == root.id
                        || row.parent_id.is_none()
                }) {
                    return Err(DbError::System(
                        "catalog replacement crossed partition ownership".into(),
                    ));
                }
                group_orphans(&mut records, partition, &root.id, &mut groups);
                Ok(Some(Rows {
                    records,
                    _hold: hold,
                }))
            },
        );
        match result {
            Ok(_) => Ok(()),
            Err(CatalogStreamError::Storage(error)) => Err(storage_error(error)),
            Err(CatalogStreamError::Producer(error)) => Err(error),
        }
    }
}
