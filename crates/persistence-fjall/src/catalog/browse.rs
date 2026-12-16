use super::{
    browse_counts, browse_cursor::BrowseCursor, browse_keys, decode_record, CatalogRecordStore,
    CatalogSort, FileEntryRecord,
};
use crate::{
    FjallStorageError, KeyspaceName, Result, SnapshotEntry, SourceReadSnapshot, VersionedEnvelope,
};

pub struct CatalogBrowseQuery<'a> {
    pub source: &'a str,
    pub parent: Option<&'a str>,
    pub directories_only: bool,
    pub show_hidden: bool,
    pub sort: CatalogSort,
    pub descending: bool,
    pub offset: usize,
    pub limit: usize,
}

pub struct CatalogBrowsePage {
    pub records: Vec<FileEntryRecord>,
    pub total: u64,
}

impl<S: crate::read_capability::SourceRecordRead> CatalogRecordStore<S> {
    pub(super) fn browse_record(
        &self,
        snapshot: &SourceReadSnapshot,
        entry: &SnapshotEntry,
    ) -> Result<FileEntryRecord> {
        let bytes = snapshot
            .get(KeyspaceName::CatalogRecords, &entry.value)?
            .ok_or(FjallStorageError::CatalogIndexCorrupt)?;
        decode_record(VersionedEnvelope::decode(&bytes)?)
    }
}

impl<S: crate::read_capability::SourceRecordRead> CatalogRecordStore<S> {
    pub fn entry_position(
        &self,
        snapshot: &SourceReadSnapshot,
        query: &CatalogBrowseQuery<'_>,
        id: &str,
    ) -> Result<Option<u64>> {
        browse_counts::require(snapshot, query.source)?;
        let Some(record) = self.get(snapshot, query.source, id)? else {
            return Ok(None);
        };
        if record.parent_id.as_deref() != query.parent
            || !query.show_hidden && (record.hidden || record.system)
        {
            return Ok(None);
        }
        let bucket = browse_keys::bucket(&record);
        let mut position = 0;
        for earlier in (0..bucket).filter(|earlier| query.show_hidden || earlier % 2 == 0) {
            position += browse_counts::count(snapshot, query.source, query.parent, earlier)?;
        }
        let prefix = browse_keys::prefix(query.source, query.parent, query.sort, bucket)?;
        let mut cursor = BrowseCursor::new(prefix, query.sort, query.descending);
        let target = super::record_key(query.source, id)?;
        loop {
            cursor.fill(self, snapshot, 64)?;
            let Some(entry) = cursor.pop() else {
                return Err(FjallStorageError::CatalogIndexCorrupt);
            };
            if entry.value == target {
                return Ok(Some(position));
            }
            position += 1;
        }
    }

    pub fn child_directory_count(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        parent: Option<&str>,
        show_hidden: bool,
    ) -> Result<u64> {
        browse_counts::require(snapshot, source)?;
        (0..4)
            .filter(|bucket| show_hidden || bucket % 2 == 0)
            .try_fold(0, |total, bucket| {
                Ok(total + browse_counts::count(snapshot, source, parent, bucket)?)
            })
    }

    pub fn browse(
        &self,
        snapshot: &SourceReadSnapshot,
        query: &CatalogBrowseQuery<'_>,
    ) -> Result<CatalogBrowsePage> {
        browse_counts::require(snapshot, query.source)?;
        if query.limit > 8_192 {
            return Err(FjallStorageError::InvalidEnvelope(
                "catalog browse page exceeds 8192".into(),
            ));
        }
        let buckets = (0..if query.directories_only { 4 } else { 8 })
            .filter(|bucket| query.show_hidden || bucket % 2 == 0)
            .collect::<Vec<_>>();
        let total = buckets.iter().try_fold(0u64, |total, bucket| {
            Ok::<_, FjallStorageError>(
                total + browse_counts::count(snapshot, query.source, query.parent, *bucket)?,
            )
        })?;
        if query.limit == 0 || query.offset as u64 >= total {
            return Ok(CatalogBrowsePage {
                records: Vec::new(),
                total,
            });
        }
        let batch = query.offset.saturating_add(query.limit).min(64);
        let mut records = Vec::with_capacity(query.limit);
        let mut skip = query.offset;
        if query.directories_only {
            self.browse_directories(snapshot, query, &buckets, batch, &mut records)?;
        } else {
            for bucket in buckets {
                let count = browse_counts::count(snapshot, query.source, query.parent, bucket)?;
                if skip as u64 >= count {
                    skip -= count as usize;
                    continue;
                }
                let prefix = browse_keys::prefix(query.source, query.parent, query.sort, bucket)?;
                let mut cursor = BrowseCursor::new(prefix, query.sort, query.descending);
                while records.len() < query.limit {
                    cursor.fill(self, snapshot, batch)?;
                    let Some(entry) = cursor.pop() else { break };
                    if skip > 0 {
                        skip -= 1;
                    } else {
                        records.push(self.browse_record(snapshot, &entry)?);
                    }
                }
                if records.len() == query.limit {
                    break;
                }
            }
        }
        Ok(CatalogBrowsePage { records, total })
    }

    fn browse_directories(
        &self,
        snapshot: &SourceReadSnapshot,
        query: &CatalogBrowseQuery<'_>,
        buckets: &[u16],
        batch: usize,
        records: &mut Vec<FileEntryRecord>,
    ) -> Result<()> {
        let mut cursors = buckets
            .iter()
            .map(|bucket| {
                Ok(BrowseCursor::new(
                    browse_keys::prefix(query.source, query.parent, CatalogSort::Name, *bucket)?,
                    CatalogSort::Name,
                    false,
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut skip = query.offset;
        while records.len() < query.limit {
            for cursor in &mut cursors {
                cursor.fill(self, snapshot, batch)?;
            }
            let selected = cursors
                .iter()
                .enumerate()
                .filter_map(|(index, cursor)| cursor.head_key().map(|key| (index, key)))
                .min_by(|left, right| left.1.cmp(right.1))
                .map(|(index, _)| index);
            let Some(index) = selected else {
                break;
            };
            let entry = cursors[index].pop().expect("selected directory entry");
            if skip > 0 {
                skip -= 1;
            } else {
                records.push(self.browse_record(snapshot, &entry)?);
            }
        }
        Ok(())
    }
}
