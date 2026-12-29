use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, LazyLock, Mutex, Weak};

const PRUNE_THRESHOLD: usize = 64;

pub trait SearchIndexReaderEvictor: Send + Sync {
    fn evict_index_dir(&self, index_dir: &Path);
}

#[derive(Default)]
struct GateState {
    active_readers: usize,
    writer_active: bool,
    waiting_writers: usize,
}

struct IndexGateSlot {
    state: Mutex<GateState>,
    condvar: Condvar,
}

impl IndexGateSlot {
    fn new() -> Self {
        Self {
            state: Mutex::new(GateState::default()),
            condvar: Condvar::new(),
        }
    }
}

pub struct SearchIndexReadGuard {
    slot: Arc<IndexGateSlot>,
}

impl Drop for SearchIndexReadGuard {
    fn drop(&mut self) {
        let mut state = self
            .slot
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.active_readers = state.active_readers.saturating_sub(1);
        if state.active_readers == 0 {
            self.slot.condvar.notify_all();
        }
    }
}

pub struct SearchIndexWriteGuard {
    slot: Arc<IndexGateSlot>,
}

impl Drop for SearchIndexWriteGuard {
    fn drop(&mut self) {
        let mut state = self
            .slot
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.writer_active = false;
        self.slot.condvar.notify_all();
    }
}

static EVICTORS: LazyLock<Mutex<Vec<Weak<dyn SearchIndexReaderEvictor>>>> =
    LazyLock::new(Mutex::default);
static GATES: LazyLock<Mutex<HashMap<PathBuf, Weak<IndexGateSlot>>>> =
    LazyLock::new(Mutex::default);

pub fn register_search_index_evictor(evictor: Arc<dyn SearchIndexReaderEvictor>) {
    let mut evictors = EVICTORS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    evictors.retain(|entry| entry.strong_count() > 0);
    let candidate = Arc::downgrade(&evictor);
    if !evictors.iter().any(|entry| Weak::ptr_eq(entry, &candidate)) {
        evictors.push(candidate);
    }
}

pub fn same_search_index_dir(left: &Path, right: &Path) -> bool {
    let left_canon = canonical_index_dir(left).unwrap_or_else(|_| left.to_path_buf());
    let right_canon = canonical_index_dir(right).unwrap_or_else(|_| right.to_path_buf());
    gate_key(&left_canon) == gate_key(&right_canon)
}

pub fn evict_search_index_readers(index_dir: &Path) -> io::Result<()> {
    let canonical = canonical_index_dir(index_dir)?;
    evict_canonical(&canonical);
    Ok(())
}

pub fn acquire_search_index_read(index_dir: &Path) -> io::Result<SearchIndexReadGuard> {
    let canonical = canonical_index_dir(index_dir)?;
    let slot = gate_slot(&canonical);
    let mut state = slot
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    while state.writer_active || state.waiting_writers > 0 {
        state = slot
            .condvar
            .wait(state)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    state.active_readers += 1;
    drop(state);
    Ok(SearchIndexReadGuard { slot })
}

pub fn quiesce_search_index_dir(index_dir: &Path) -> io::Result<SearchIndexWriteGuard> {
    let canonical = canonical_index_dir(index_dir)?;
    let slot = gate_slot(&canonical);
    let mut state = slot
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.waiting_writers += 1;
    while state.writer_active || state.active_readers > 0 {
        state = slot
            .condvar
            .wait(state)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    state.waiting_writers -= 1;
    state.writer_active = true;
    drop(state);
    evict_canonical(&canonical);
    Ok(SearchIndexWriteGuard { slot })
}

fn evict_canonical(canonical: &Path) {
    let live: Vec<Arc<dyn SearchIndexReaderEvictor>> = {
        let mut evictors = EVICTORS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        evictors.retain(|entry| entry.strong_count() > 0);
        evictors.iter().filter_map(Weak::upgrade).collect()
    };
    for evictor in live {
        evictor.evict_index_dir(canonical);
    }
}

fn gate_slot(canonical: &Path) -> Arc<IndexGateSlot> {
    let key = gate_key(canonical);
    let mut gates = GATES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if gates.len() > PRUNE_THRESHOLD {
        gates.retain(|_, slot| slot.strong_count() > 0);
    }
    if let Some(slot) = gates.get(&key).and_then(Weak::upgrade) {
        return slot;
    }
    let slot = Arc::new(IndexGateSlot::new());
    gates.insert(key, Arc::downgrade(&slot));
    slot
}

fn canonical_index_dir(path: &Path) -> io::Result<PathBuf> {
    canonicalize_or_resolve(path)
}

fn canonicalize_or_resolve(path: &Path) -> io::Result<PathBuf> {
    match std::fs::canonicalize(path) {
        Ok(canonical) => Ok(canonical),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let parent = path.parent().ok_or_else(|| {
                io::Error::new(
                    error.kind(),
                    format!("cannot resolve index path without parent: {}", error),
                )
            })?;
            let file_name = path.file_name().ok_or_else(|| {
                io::Error::new(
                    error.kind(),
                    format!("cannot resolve index path without file name: {}", error),
                )
            })?;
            let base = if parent.as_os_str().is_empty() {
                std::fs::canonicalize(std::env::current_dir()?)?
            } else {
                canonicalize_or_resolve(parent)?
            };
            Ok(base.join(file_name))
        }
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn gate_key(canonical: &Path) -> PathBuf {
    PathBuf::from(canonical.to_string_lossy().to_lowercase())
}

#[cfg(not(windows))]
fn gate_key(canonical: &Path) -> PathBuf {
    canonical.to_path_buf()
}

#[cfg(test)]
#[path = "../../tests/unit/import_analysis/search_index_gate.rs"]
mod tests;
