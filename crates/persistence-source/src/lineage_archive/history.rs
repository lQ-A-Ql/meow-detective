use super::{family, open_store, reader, scan, storage_error, Error, Index, NativeRecord, Result};
use persistence_fjall::{decode_key, KeyPart, ScanDirection, SourceReadSnapshot};
use persistence_sqlite::repositories::LineageArchiveRegistration as Registration;
use std::{
    collections::{hash_map::RandomState, HashMap},
    hash::BuildHasher,
    path::Path,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};

const HISTORY_WORDS: usize = 256 * 1024;

/// A complete negative filter and exact lookups over the same archive snapshot.
/// Build only when the caller holds the additional memory permit.
pub struct ArchiveHistory {
    registrations: Vec<Registration>,
    snapshot: SourceReadSnapshot,
    keys: Rc<HistoryKeys>,
    nodes: reader::ProofNodes,
}

#[derive(Clone)]
struct HistoryKeys {
    hasher: RandomState,
    entries: Vec<u64>,
}

impl HistoryKeys {
    fn new() -> Self {
        Self {
            hasher: RandomState::new(),
            entries: vec![0; HISTORY_WORDS],
        }
    }

    fn remember(&mut self, index: Index, id: &str) {
        for bit in self.positions(index, id) {
            self.entries[bit / 64] |= 1 << (bit % 64);
        }
    }

    fn excludes(&self, index: Index, id: &str) -> bool {
        self.positions(index, id)
            .into_iter()
            .any(|bit| self.entries[bit / 64] & (1 << (bit % 64)) == 0)
    }

    fn positions(&self, index: Index, id: &str) -> [usize; 4] {
        let start = self.hasher.hash_one((0u8, index, id));
        let step = self.hasher.hash_one((1u8, index, id)) | 1;
        std::array::from_fn(|i| {
            (start.wrapping_add(step.wrapping_mul(i as u64)) as usize) % (HISTORY_WORDS * 64)
        })
    }
}

impl ArchiveHistory {
    pub const FILTER_BYTES: u64 = (HISTORY_WORDS * std::mem::size_of::<u64>()) as u64;

    pub fn prepare(
        root: &Path,
        registrations: Vec<Registration>,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        HistoryMemo::default().prepare(
            open_store(root, false)?.database().read_snapshot(),
            registrations,
            cancel,
        )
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

// One advisory filter per session. Entries from older branch views can only
// add false positives: exact lookups always use the requested registered list.
#[derive(Default)]
pub(super) struct HistoryMemo {
    entries: HashMap<(String, u64, String), Vec<Registration>>,
    keys: Option<Rc<HistoryKeys>>,
}

impl HistoryMemo {
    pub(super) fn prepare(
        &mut self,
        snapshot: SourceReadSnapshot,
        registrations: Vec<Registration>,
        cancel: &AtomicBool,
    ) -> Result<ArchiveHistory> {
        let check = || {
            if cancel.load(Ordering::Acquire) {
                Err(Error::Database(persistence_sqlite::DbError::ReadCancelled))
            } else {
                Ok(())
            }
        };
        check()?;
        let first = registrations.first().map(|entry| &entry.seal);
        let scope = first.map(|seal| (seal.source_id.clone(), seal.revision, seal.kind.clone()));
        let previous = scope.as_ref().and_then(|key| self.entries.get(key));
        let prefix = previous.map_or(0, |entries| {
            entries
                .iter()
                .zip(&registrations)
                .take_while(|(stored, current)| stored == current)
                .count()
        });
        // An older high-water view can use the same superset filter without
        // forgetting that the longer prefix has also been verified.
        let retain_longer =
            previous.is_some_and(|entries| prefix == registrations.len() && entries.len() > prefix);

        for registration in &registrations {
            check()?;
            let seal = &registration.seal;
            if first.is_some_and(|first| {
                (seal.source_id.as_str(), seal.revision, seal.kind.as_str())
                    != (
                        first.source_id.as_str(),
                        first.revision,
                        first.kind.as_str(),
                    )
            }) {
                return Err(Error::Conflict("archive history scope"));
            }
            reader::validate_seal(&snapshot, seal)?;
        }
        if registrations
            .windows(2)
            .any(|pair| pair[0].sequence >= pair[1].sequence)
        {
            return Err(Error::Conflict("archive history registration order"));
        }
        let keys = if let Some(keys) = self.keys.as_ref().filter(|_| prefix == registrations.len())
        {
            Rc::clone(keys)
        } else {
            let mut keys = self
                .keys
                .as_ref()
                .map_or_else(HistoryKeys::new, |keys| (**keys).clone());
            for registration in &registrations[prefix..] {
                add_archive_keys(&snapshot, &registration.seal, &mut keys, check)?;
            }
            Rc::new(keys)
        };
        check()?;
        if !retain_longer {
            if let Some(scope) = scope {
                self.entries.insert(scope, registrations.clone());
            }
        }
        self.keys = Some(Rc::clone(&keys));
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveAssertionHistory",
            reused_archives = prefix, scanned_archives = registrations.len() - prefix,
            "prepared historical assertion index");
        Ok(ArchiveHistory {
            registrations,
            snapshot,
            keys,
            nodes: reader::ProofNodes::default(),
        })
    }
}

fn add_archive_keys(
    snapshot: &SourceReadSnapshot,
    seal: &persistence_sqlite::repositories::ArchiveSeal,
    keys: &mut HistoryKeys,
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    let mut counts = [0u64; 2];
    let digest = scan::index_digest_visit(snapshot, &seal.storage_key, |name, key, value| {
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
    Ok(())
}

pub(super) fn history_id(
    name: &str,
    scope: &str,
    count: u64,
    key: &[u8],
    value: &[u8],
) -> Result<String> {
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
