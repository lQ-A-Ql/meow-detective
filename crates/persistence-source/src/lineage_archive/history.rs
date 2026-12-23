use super::{family, open_store, reader, scan, storage_error, Error, Index, NativeRecord, Result};
use persistence_fjall::{decode_key, KeyPart, ScanDirection, SourceReadSnapshot};
use persistence_sqlite::repositories::LineageArchiveRegistration as Registration;
use std::{
    collections::{hash_map::RandomState, HashSet},
    hash::BuildHasher,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_HISTORY_KEYS: u64 = 262_144;

/// A complete negative filter and exact lookups over the same archive snapshot.
/// Build only when the caller holds the additional memory permit.
pub struct ArchiveHistory {
    registrations: Vec<Registration>,
    snapshot: SourceReadSnapshot,
    keys: HistoryKeys,
    nodes: reader::ProofNodes,
}

struct HistoryKeys {
    hasher: RandomState,
    entries: HashSet<u64>,
}

impl HistoryKeys {
    fn new(capacity: usize) -> Self {
        Self {
            hasher: RandomState::new(),
            entries: HashSet::with_capacity(capacity),
        }
    }

    fn remember(&mut self, index: Index, id: &str) {
        self.entries.insert(self.hasher.hash_one((index, id)));
    }

    fn excludes(&self, index: Index, id: &str) -> bool {
        !self.entries.contains(&self.hasher.hash_one((index, id)))
    }
}

impl ArchiveHistory {
    pub fn fits(registrations: &[Registration]) -> bool {
        !registrations.is_empty() && history_key_count(registrations).is_some()
    }

    pub fn prepare(
        root: &Path,
        registrations: Vec<Registration>,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let capacity =
            history_key_count(&registrations).ok_or(Error::Limit("archive history filter"))?;
        let snapshot = open_store(root, false)?.database().read_snapshot();
        let mut keys = HistoryKeys::new(capacity);
        let check = || {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Database(persistence_sqlite::DbError::ReadCancelled));
            }
            Ok(())
        };

        for registration in &registrations {
            check()?;
            let seal = &registration.seal;
            reader::validate_seal(&snapshot, seal)?;
            let mut counts = [0u64; 2];
            let digest =
                scan::index_digest_visit(&snapshot, &seal.storage_key, |name, key, value| {
                    check()?;
                    let (index, slot) = if name == family(Index::Head) {
                        (Index::Head, 0)
                    } else if name == family(Index::Version) {
                        (Index::Version, 1)
                    } else {
                        return Ok(());
                    };
                    counts[slot] += 1;
                    if counts[slot] > seal.count {
                        return Err(Error::Conflict("archive history index count"));
                    }
                    let id = history_id(name, &seal.storage_key, seal.count, key, value)?;
                    keys.remember(index, &id);
                    Ok(())
                })?;
            if digest != seal.index_digest || counts != [seal.count; 2] {
                return Err(Error::Conflict("archive history indexes"));
            }
        }

        Ok(Self {
            registrations,
            snapshot,
            keys,
            nodes: reader::ProofNodes::default(),
        })
    }

    pub fn lookup(&mut self, index: Index, id: &str) -> Result<Option<NativeRecord>> {
        let (cursor, direction) = match index {
            Index::Head => (None, ScanDirection::Reverse),
            Index::Version => (Some(0), ScanDirection::Forward),
            _ => return Err(Error::Invalid("archive history index")),
        };
        if self.keys.excludes(index, id) {
            return Ok(None);
        }
        for registration in self.registrations.iter().rev() {
            let seal = &registration.seal;
            self.nodes.select(&seal.storage_key);
            if let Some(hit) = reader::scan_index(
                &self.snapshot,
                &mut self.nodes,
                seal,
                (index, id),
                cursor,
                direction,
                1,
            )?
            .pop()
            {
                return Ok(Some(hit.record));
            }
        }
        Ok(None)
    }
}

fn history_key_count(registrations: &[Registration]) -> Option<usize> {
    registrations
        .iter()
        .try_fold(0u64, |count, r| {
            count.checked_add(r.seal.count.checked_mul(2)?)
        })
        .filter(|&count| count <= MAX_HISTORY_KEYS)
        .map(|count| count as usize)
}

fn history_id(name: &str, scope: &str, count: u64, key: &[u8], value: &[u8]) -> Result<String> {
    let (decoded_family, parts) = decode_key(key).map_err(storage_error)?;
    let [KeyPart::Bytes(stored_scope), KeyPart::Bytes(id), KeyPart::U64(ordinal)] =
        parts.as_slice()
    else {
        return Err(Error::Conflict("archive history index key"));
    };
    if decoded_family != name
        || stored_scope != scope.as_bytes()
        || *ordinal == 0
        || *ordinal > count
        || value != ordinal.to_be_bytes()
    {
        return Err(Error::Conflict("archive history index key"));
    }
    String::from_utf8(id.clone()).map_err(|_| Error::Conflict("archive history index identity"))
}

#[cfg(test)]
#[path = "../../tests/unit/lineage_archive_history.rs"]
mod tests;
