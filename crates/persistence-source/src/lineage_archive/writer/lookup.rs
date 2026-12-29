use std::collections::{hash_map::RandomState, HashMap, HashSet};
use std::hash::BuildHasher;

use persistence_fjall::{KeyspaceName, ScanDirection, SourceReadSnapshot, WriteAction};

use super::ArchiveWriter;
use crate::lineage_archive::{
    index_key, record_key, storage_error, Error, Index, NativeRecord, Result,
};

const MAX_FINGERPRINTS: usize = 1024 * 1024;

// Buffered entries are limited by the writer's action budget. Fingerprints only
// rule out misses; all matches are checked against the actual key and record.
#[derive(Default)]
pub(super) struct PendingLookups {
    batch: u64,
    heads: HashMap<String, u64>,
    versions: HashMap<String, u64>,
    slots: HashMap<u64, usize>,
    fingerprints: Fingerprints,
    hasher: RandomState,
}

impl PendingLookups {
    pub(super) fn for_records(count: u64) -> Self {
        Self {
            fingerprints: Fingerprints::for_records(count),
            ..Self::default()
        }
    }

    pub(super) fn record(
        &mut self,
        record: &NativeRecord,
        ordinal: u64,
        (record_batch, slot): (u64, usize),
        batch: u64,
    ) {
        if self.batch != batch {
            self.heads.clear();
            self.versions.clear();
            self.slots.clear();
            self.batch = batch;
        }
        let id = record.version.identity();
        for (index, key) in [
            (Index::Head, id.logical_key()),
            (Index::Version, id.version_id()),
        ] {
            match index {
                Index::Head => &mut self.heads,
                _ => &mut self.versions,
            }
            .insert(key.to_owned(), ordinal);
            self.fingerprints
                .remember(self.hasher.hash_one((index, key)));
        }
        if record_batch == batch {
            self.slots.insert(ordinal, slot);
        }
    }
}

#[derive(Default)]
struct Fingerprints {
    entries: HashSet<u64>,
    overflowed: bool,
}

impl Fingerprints {
    fn for_records(count: u64) -> Self {
        let capacity = count.saturating_mul(2).min(MAX_FINGERPRINTS as u64) as usize;
        Self {
            entries: HashSet::with_capacity(capacity),
            overflowed: false,
        }
    }

    fn remember(&mut self, fingerprint: u64) {
        if self.overflowed {
            return;
        }
        if self.entries.len() < MAX_FINGERPRINTS {
            self.entries.insert(fingerprint);
        } else if !self.entries.contains(&fingerprint) {
            // Once a fingerprint is omitted, only the actual index can prove absence.
            self.overflowed = true;
        }
    }

    fn excludes(&self, fingerprint: u64) -> bool {
        !self.overflowed && !self.entries.contains(&fingerprint)
    }
}

impl ArchiveWriter {
    pub(super) fn lookup_or_history(
        &self,
        index: Index,
        key: &str,
        history: &mut impl FnMut(Index, &str) -> Result<Option<NativeRecord>>,
    ) -> Result<Option<NativeRecord>> {
        if let Some(record) = self.lookup(index, key)? {
            return Ok(Some(record));
        }
        history(index, key)
    }

    pub(super) fn lookup(&self, index: Index, key: &str) -> Result<Option<NativeRecord>> {
        if self.tree.count == 0 {
            return Ok(None);
        }
        if let Some(prepared) = &self.prepared {
            return self.lookup_stored(&prepared.snapshot, index, key);
        }
        let state = &self.lookups;
        if state
            .fingerprints
            .excludes(state.hasher.hash_one((index, key)))
        {
            return Ok(None);
        }
        if state.batch == self.buffer.batches {
            let pending = match index {
                Index::Head => state.heads.get(key),
                _ => state.versions.get(key),
            };
            if let Some(&ordinal) = pending {
                if let Some(&slot) = state.slots.get(&ordinal) {
                    let WriteAction::Put { value, .. } = &self.buffer.actions[slot] else {
                        unreachable!("archive buffer only writes records")
                    };
                    return Ok(Some(serde_json::from_slice(value)?));
                }
                let snapshot = self.store.database().read_snapshot();
                return self.read_stored(&snapshot, ordinal, index, key).map(Some);
            }
        }
        self.lookup_stored(&self.store.database().read_snapshot(), index, key)
    }

    fn lookup_stored(
        &self,
        snapshot: &SourceReadSnapshot,
        index: Index,
        key: &str,
    ) -> Result<Option<NativeRecord>> {
        let prefix = index_key(&self.scope, index, key, None)?;
        let before = self
            .tree
            .count
            .checked_add(1)
            .map(|n| index_key(&self.scope, index, key, Some(n)))
            .transpose()?;
        let Some(hit) = snapshot
            .keyset(
                KeyspaceName::Meta,
                &prefix,
                before.as_deref(),
                ScanDirection::Reverse,
                1,
            )
            .map_err(storage_error)?
            .pop()
        else {
            return Ok(None);
        };
        let ordinal = u64::from_be_bytes(
            hit.value
                .try_into()
                .map_err(|_| Error::Invalid("archive index ordinal"))?,
        );
        if ordinal == 0
            || ordinal > self.tree.count
            || hit.key != index_key(&self.scope, index, key, Some(ordinal))?
        {
            return Err(Error::Conflict("archive index position"));
        }
        self.read_stored(snapshot, ordinal, index, key).map(Some)
    }

    fn read_stored(
        &self,
        snapshot: &SourceReadSnapshot,
        ordinal: u64,
        index: Index,
        key: &str,
    ) -> Result<NativeRecord> {
        let bytes = snapshot
            .get(KeyspaceName::Meta, &record_key(&self.scope, ordinal)?)
            .map_err(storage_error)?
            .ok_or(Error::NotFound("archive index record"))?;
        let record: NativeRecord = serde_json::from_slice(&bytes)?;
        let id = record.version.identity();
        let indexed = if index == Index::Head {
            id.logical_key()
        } else {
            id.version_id()
        };
        if indexed != key {
            return Err(Error::Conflict("archive index identity"));
        }
        Ok(record)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/lineage_archive_fingerprints.rs"]
mod tests;
