use super::{open_store, reader, storage_error, Error, Index, NativeRecord, Result, SourceStore};
use persistence_fjall::{decode_key, KeyPart, SourceReadSnapshot};
use persistence_sqlite::repositories::LineageArchiveRegistration as Registration;
use std::{
    cell::RefCell,
    collections::{hash_map::RandomState, HashMap, VecDeque},
    hash::BuildHasher,
    path::Path,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub(super) use self::assertion_store::AssertionHistoryMemo;
use self::store::HistoryStore;

mod assertion_store;
mod store;

const HISTORY_WORDS: usize = 256 * 1024;
const MAX_HISTORY_MEMO_SCOPES: usize = 8;

type HistoryScopeKey = (String, u64, String);

/// A complete negative filter and exact lookups over a verified scratch SQLite
/// index of the sealed archive history. Build only when the caller holds the
/// additional memory permit. No Fjall snapshots or reads occur during lookup.
pub struct ArchiveHistory {
    max_sequence: i64,
    keys: Rc<HistoryKeys>,
    store: Option<Rc<RefCell<HistoryStore>>>,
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
        HistoryMemo::default().prepare(root, open_store(root, false)?, registrations, cancel)
    }

    pub fn lookup(&mut self, index: Index, id: &str) -> Result<Option<NativeRecord>> {
        if !matches!(index, Index::Head | Index::Version) {
            return Err(Error::Invalid("archive history index"));
        }
        if self.keys.excludes(index, id) {
            return Ok(None);
        }
        let Some(store) = self.store.as_ref() else {
            return Ok(None);
        };
        store.borrow().lookup(index, id, self.max_sequence)
    }
}

struct HistoryScopeEntry {
    registrations: Vec<Registration>,
    keys: Rc<HistoryKeys>,
    store: Option<Rc<RefCell<HistoryStore>>>,
}

struct PreparedScope {
    keys: Rc<HistoryKeys>,
    store: Rc<RefCell<HistoryStore>>,
    reused: usize,
    scanned: usize,
    retain_longer: bool,
}

// Per-scope advisory filters and verified scratch indexes bounded by LRU count
// so one source's history cannot inflate Bloom false positives for another.
#[derive(Default)]
pub(super) struct HistoryMemo {
    entries: HashMap<HistoryScopeKey, HistoryScopeEntry>,
    order: VecDeque<HistoryScopeKey>,
}

impl HistoryMemo {
    pub(super) fn prepare(
        &mut self,
        root: &Path,
        store: Arc<SourceStore>,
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
        let Some(first) = registrations.first().map(|entry| &entry.seal) else {
            return Ok(ArchiveHistory {
                max_sequence: 0,
                keys: Rc::new(HistoryKeys::new()),
                store: None,
            });
        };
        let max_sequence = i64::try_from(
            registrations
                .last()
                .expect("nonempty registrations")
                .sequence,
        )
        .map_err(|_| Error::Invalid("archive sequence"))?;
        let scope = (first.source_id.clone(), first.revision, first.kind.clone());
        let snapshot = store.database().read_snapshot();
        validate_registrations(&snapshot, first, &registrations, check)?;
        let prepared = self.build_or_reuse(root, &snapshot, &scope, &registrations, check)?;
        drop(snapshot);
        check()?;
        self.record_scope_entry(
            scope,
            &registrations,
            Rc::clone(&prepared.keys),
            Some(Rc::clone(&prepared.store)),
            prepared.retain_longer,
        );
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveAssertionHistory",
            reused_archives = prepared.reused, scanned_archives = prepared.scanned,
            "prepared historical assertion index");
        Ok(ArchiveHistory {
            max_sequence,
            keys: prepared.keys,
            store: Some(prepared.store),
        })
    }

    fn build_or_reuse(
        &self,
        root: &Path,
        snapshot: &SourceReadSnapshot,
        scope: &HistoryScopeKey,
        registrations: &[Registration],
        check: impl Fn() -> Result<()>,
    ) -> Result<PreparedScope> {
        let previous = self.entries.get(scope);
        let prefix = previous.map_or(0, |entry| {
            entry
                .registrations
                .iter()
                .zip(registrations)
                .take_while(|(stored, current)| stored == current)
                .count()
        });
        if let Some(entry) =
            previous.filter(|entry| prefix == registrations.len() && entry.store.is_some())
        {
            let retain_longer = entry.registrations.len() > prefix;
            return Ok(PreparedScope {
                keys: Rc::clone(&entry.keys),
                store: Rc::clone(entry.store.as_ref().expect("checked store")),
                reused: prefix,
                scanned: 0,
                retain_longer,
            });
        }
        let can_extend = previous.is_some_and(|entry| {
            prefix > 0 && prefix == entry.registrations.len() && entry.store.is_some()
        });
        let (mut keys, history_store, start) = if can_extend {
            let entry = previous.expect("previous scope entry");
            (
                (*entry.keys).clone(),
                Rc::clone(entry.store.as_ref().expect("checked store")),
                prefix,
            )
        } else {
            (
                HistoryKeys::new(),
                Rc::new(RefCell::new(HistoryStore::open(root)?)),
                0,
            )
        };
        for registration in &registrations[start..] {
            history_store
                .borrow_mut()
                .append_archive(snapshot, registration, &mut keys, &check)?;
        }
        Ok(PreparedScope {
            keys: Rc::new(keys),
            store: history_store,
            reused: start,
            scanned: registrations.len() - start,
            retain_longer: false,
        })
    }

    fn record_scope_entry(
        &mut self,
        scope: HistoryScopeKey,
        registrations: &[Registration],
        keys: Rc<HistoryKeys>,
        store: Option<Rc<RefCell<HistoryStore>>>,
        retain_longer: bool,
    ) {
        self.order.retain(|existing| existing != &scope);
        if retain_longer {
            self.order.push_back(scope);
            return;
        }
        if !self.entries.contains_key(&scope) && self.entries.len() >= MAX_HISTORY_MEMO_SCOPES {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
        self.order.push_back(scope.clone());
        self.entries.insert(
            scope,
            HistoryScopeEntry {
                registrations: registrations.to_vec(),
                keys,
                store,
            },
        );
    }
}

fn validate_registrations(
    snapshot: &SourceReadSnapshot,
    first: &persistence_sqlite::repositories::ArchiveSeal,
    registrations: &[Registration],
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    for registration in registrations {
        check()?;
        let seal = &registration.seal;
        if (seal.source_id.as_str(), seal.revision, seal.kind.as_str())
            != (
                first.source_id.as_str(),
                first.revision,
                first.kind.as_str(),
            )
        {
            return Err(Error::Conflict("archive history scope"));
        }
        reader::validate_seal(snapshot, seal)?;
    }
    if registrations
        .windows(2)
        .any(|pair| pair[0].sequence >= pair[1].sequence)
    {
        return Err(Error::Conflict("archive history registration order"));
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
