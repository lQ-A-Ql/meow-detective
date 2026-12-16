use std::collections::VecDeque;

use super::{browse_keys, CatalogRecordStore, CatalogSort};
use crate::{KeyspaceName, Result, ScanDirection, SnapshotEntry, SourceReadSnapshot};

pub(super) struct BrowseCursor {
    prefix: Vec<u8>,
    sort: CatalogSort,
    descending: bool,
    after: Option<Vec<u8>>,
    group: Option<Vec<u8>>,
    upper: Option<Vec<u8>>,
    finished: bool,
    entries: VecDeque<SnapshotEntry>,
}

impl BrowseCursor {
    pub(super) fn new(prefix: Vec<u8>, sort: CatalogSort, descending: bool) -> Self {
        Self {
            prefix,
            sort,
            descending,
            after: None,
            group: None,
            upper: None,
            finished: false,
            entries: VecDeque::new(),
        }
    }

    pub(super) fn fill<S: crate::read_capability::SourceRecordRead>(
        &mut self,
        catalog: &CatalogRecordStore<S>,
        snapshot: &SourceReadSnapshot,
        limit: usize,
    ) -> Result<()> {
        if !self.entries.is_empty() || self.finished {
            return Ok(());
        }
        if self.descending && self.sort != CatalogSort::Name {
            return self.fill_descending_group(catalog, snapshot, limit);
        }
        let entries = snapshot.keyset(
            KeyspaceName::CatalogIndexes,
            &self.prefix,
            self.after.as_deref(),
            if self.descending {
                ScanDirection::Reverse
            } else {
                ScanDirection::Forward
            },
            limit,
        )?;
        self.finished = entries.len() < limit;
        self.after = entries.last().map(|entry| entry.key.clone());
        self.entries = entries.into();
        Ok(())
    }

    fn fill_descending_group<S: crate::read_capability::SourceRecordRead>(
        &mut self,
        catalog: &CatalogRecordStore<S>,
        snapshot: &SourceReadSnapshot,
        limit: usize,
    ) -> Result<()> {
        loop {
            if self.group.is_none() {
                let previous = snapshot.keyset(
                    KeyspaceName::CatalogIndexes,
                    &self.prefix,
                    self.upper.as_deref(),
                    ScanDirection::Reverse,
                    1,
                )?;
                let Some(last) = previous.first() else {
                    self.finished = true;
                    return Ok(());
                };
                let record = catalog.browse_record(snapshot, last)?;
                let mut group = self.prefix.clone();
                group.extend(browse_keys::primary(&record, self.sort)?);
                self.group = Some(group);
                self.after = None;
            }
            let entries = snapshot.keyset(
                KeyspaceName::CatalogIndexes,
                self.group.as_ref().expect("selected sort group"),
                self.after.as_deref(),
                ScanDirection::Forward,
                limit,
            )?;
            self.after = entries.last().map(|entry| entry.key.clone());
            if entries.len() < limit {
                self.upper = self.group.take();
                self.after = None;
            }
            if !entries.is_empty() {
                self.entries = entries.into();
                return Ok(());
            }
        }
    }

    pub(super) fn head_key(&self) -> Option<&[u8]> {
        self.entries
            .front()
            .map(|entry| &entry.key[self.prefix.len()..])
    }

    pub(super) fn pop(&mut self) -> Option<SnapshotEntry> {
        self.entries.pop_front()
    }
}
