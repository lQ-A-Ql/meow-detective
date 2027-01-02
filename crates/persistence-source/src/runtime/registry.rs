use super::StorageRuntimeError;
use persistence_fjall::{DatabaseConfig, FjallStorageError, SourceStore};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
};

const MAX_CACHED_SOURCE_STORES: usize = 4;

#[derive(Default)]
struct Registry {
    stores: HashMap<PathBuf, CachedStore>,
    opening: HashMap<PathBuf, Weak<Mutex<()>>>,
    closing: HashSet<PathBuf>,
    retiring: HashMap<PathBuf, Weak<RetiredStore>>,
    clock: u64,
}

struct CachedStore {
    store: Arc<SourceStore>,
    last_used: u64,
    catalog_base: bool,
}

// An idle store stays discoverable until the last cache-owned reference has
// been dropped. Either eviction or a concurrent closer may do the work.
type RetiredStore = Mutex<Option<CachedStore>>;

fn drop_retired_store(store: &RetiredStore) {
    // Keep the per-generation lock until destruction is done, not the global
    // registry lock. This operation never waits for external readers to drop.
    let mut pending = store
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    drop(pending.take());
}

fn drop_retired_stores(stores: Vec<Arc<RetiredStore>>) {
    for store in stores {
        drop_retired_store(&store);
    }
}

static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();

struct ClosingMark {
    paths: Vec<PathBuf>,
}

impl Drop for ClosingMark {
    fn drop(&mut self) {
        let Some(registry) = REGISTRY.get() else {
            return;
        };
        if let Ok(mut registry) = registry.lock() {
            for path in &self.paths {
                registry.closing.remove(path);
            }
        }
    }
}

pub struct SourceStoreCloseGuard {
    root: PathBuf,
    _shared: persistence_fjall::SharedSourceStoreCloseGuard,
    _sql: Option<crate::control::connections::SourceGenerationGcGuard>,
    _closing: ClosingMark,
}

impl SourceStoreCloseGuard {
    pub fn open_exclusive(
        &self,
        config: DatabaseConfig,
    ) -> Result<SourceStore, StorageRuntimeError> {
        SourceStore::open(&self.root, config).map_err(StorageRuntimeError::Source)
    }
}

pub(super) fn source_storage_root(
    case_root: &Path,
    source_id: &str,
) -> Result<PathBuf, StorageRuntimeError> {
    validate_source_id(source_id)?;
    crate::control::current_source_generation_root(
        case_root,
        &domain::DataSourceId(source_id.to_owned()),
    )
    .map_err(StorageRuntimeError::Control)
}

pub(super) fn open_source_control(
    case_root: &Path,
    source_id: &str,
) -> Result<(rusqlite::Connection, PathBuf), StorageRuntimeError> {
    validate_source_id(source_id)?;
    crate::control::generation::open_current_source_generation(
        case_root,
        &domain::DataSourceId(source_id.to_owned()),
    )
    .map_err(StorageRuntimeError::Control)
}

fn validate_source_id(source_id: &str) -> Result<(), StorageRuntimeError> {
    let mut components = Path::new(source_id).components();
    let valid = !source_id.is_empty()
        && !source_id.contains('\0')
        && !source_id.contains('/')
        && !source_id.contains('\\')
        && !source_id.contains(':')
        && matches!(components.next(), Some(std::path::Component::Normal(_)))
        && components.next().is_none();
    if valid {
        Ok(())
    } else {
        Err(StorageRuntimeError::InvalidSourceId(source_id.to_owned()))
    }
}

pub(super) fn open_store(
    source_root: &Path,
    config: DatabaseConfig,
) -> Result<Arc<SourceStore>, StorageRuntimeError> {
    let source_root = std::fs::canonicalize(source_root)
        .map_err(|error| StorageRuntimeError::Source(FjallStorageError::Io(error)))?;
    // Select the cache after canonicalization so all handles to the same
    // case archive use the same policy, regardless of which caller opens it.
    let config = if source_root.file_name()
        == Some(std::ffi::OsStr::new(crate::lineage_archive::DIRECTORY_NAME))
    {
        config.for_lineage_archive()
    } else {
        config
    };
    let registry = REGISTRY.get_or_init(|| Mutex::new(Registry::default()));
    let open_lock = {
        let mut registry = registry
            .lock()
            .map_err(|_| StorageRuntimeError::RegistryPoisoned)?;
        if registry
            .closing
            .iter()
            .any(|prefix| source_root.starts_with(prefix))
        {
            return Err(StorageRuntimeError::SourceClosing(source_root));
        }
        registry.opening.retain(|_, lock| lock.strong_count() > 0);
        registry.clock = registry.clock.saturating_add(1);
        let last_used = registry.clock;
        if let Some(cached) = registry.stores.get_mut(&source_root) {
            cached.last_used = last_used;
            let store = Arc::clone(&cached.store);
            remember_catalog(&mut registry, &store, last_used);
            let retired = take_idle_stores(&mut registry);
            drop(registry);
            drop_retired_stores(retired);
            return Ok(store);
        }
        if let Some(lock) = registry.opening.get(&source_root).and_then(Weak::upgrade) {
            lock
        } else {
            let lock = Arc::new(Mutex::new(()));
            registry
                .opening
                .insert(source_root.clone(), Arc::downgrade(&lock));
            lock
        }
    };
    let _open_guard = open_lock
        .lock()
        .map_err(|_| StorageRuntimeError::RegistryPoisoned)?;
    {
        let mut registry = registry
            .lock()
            .map_err(|_| StorageRuntimeError::RegistryPoisoned)?;
        if registry
            .closing
            .iter()
            .any(|prefix| source_root.starts_with(prefix))
        {
            return Err(StorageRuntimeError::SourceClosing(source_root));
        }
        registry.clock = registry.clock.saturating_add(1);
        let last_used = registry.clock;
        if let Some(cached) = registry.stores.get_mut(&source_root) {
            cached.last_used = last_used;
            let store = Arc::clone(&cached.store);
            remember_catalog(&mut registry, &store, last_used);
            let retired = take_idle_stores(&mut registry);
            drop(registry);
            drop_retired_stores(retired);
            return Ok(store);
        }
    }
    let store = persistence_fjall::open_shared_source_store(&source_root, config)
        .map_err(StorageRuntimeError::Source)?;
    let mut registry = registry
        .lock()
        .map_err(|_| StorageRuntimeError::RegistryPoisoned)?;
    registry.clock = registry.clock.saturating_add(1);
    let last_used = registry.clock;
    registry
        .stores
        .entry(source_root)
        .or_insert_with(|| CachedStore {
            store: Arc::clone(&store),
            last_used,
            catalog_base: false,
        });
    remember_catalog(&mut registry, &store, last_used);
    let retired = take_idle_stores(&mut registry);
    drop(registry);
    drop_retired_stores(retired);
    Ok(store)
}

pub fn close_source_store(
    case_root: impl AsRef<Path>,
    source_id: &str,
) -> Result<Option<SourceStoreCloseGuard>, StorageRuntimeError> {
    validate_source_id(source_id)?;
    let source_directory =
        canonicalize_or_resolve(&case_root.as_ref().join("sources").join(source_id))?;
    let sql = if source_directory.exists() {
        let Some(guard) = crate::control::connections::begin_source_close(&source_directory)
            .map_err(StorageRuntimeError::Control)?
        else {
            return Ok(None);
        };
        Some(guard)
    } else {
        None
    };
    close_source_directory(source_directory, sql)
}

fn close_source_directory(
    directory: PathBuf,
    sql: Option<crate::control::connections::SourceGenerationGcGuard>,
) -> Result<Option<SourceStoreCloseGuard>, StorageRuntimeError> {
    let registry = REGISTRY.get_or_init(|| Mutex::new(Registry::default()));
    let (removed, retiring) = {
        let mut registry = registry
            .lock()
            .map_err(|_| StorageRuntimeError::RegistryPoisoned)?;
        if registry
            .closing
            .iter()
            .any(|path| path.starts_with(&directory) || directory.starts_with(path))
        {
            return Ok(None);
        }
        let paths = registry
            .stores
            .keys()
            .filter(|path| path.starts_with(&directory))
            .cloned()
            .collect::<Vec<_>>();
        if registry
            .opening
            .iter()
            .any(|(path, lock)| path.starts_with(&directory) && lock.strong_count() > 0)
        {
            return Ok(None);
        }
        registry.closing.insert(directory.clone());
        let removed = paths
            .iter()
            .filter_map(|path| registry.stores.remove(path))
            .collect::<Vec<_>>();
        let retiring = registry
            .retiring
            .iter()
            .filter(|(path, _)| path.starts_with(&directory))
            .filter_map(|(_, store)| store.upgrade())
            .collect();
        (removed, retiring)
    };
    let closing = ClosingMark {
        paths: vec![directory.clone()],
    };
    drop(removed);
    drop_retired_stores(retiring);
    let Some(shared) = persistence_fjall::close_shared_source_stores_under(&directory)
        .map_err(StorageRuntimeError::Source)?
    else {
        return Ok(None);
    };
    Ok(Some(SourceStoreCloseGuard {
        root: directory,
        _shared: shared,
        _sql: sql,
        _closing: closing,
    }))
}

pub fn close_source_store_at_path(
    source_root: &Path,
) -> Result<Option<SourceStoreCloseGuard>, StorageRuntimeError> {
    let source_root = canonicalize_or_resolve(source_root)?;
    let registry = REGISTRY.get_or_init(|| Mutex::new(Registry::default()));
    let (cached, retiring) = {
        let mut registry = registry
            .lock()
            .map_err(|_| StorageRuntimeError::RegistryPoisoned)?;
        let blocked = if registry
            .closing
            .iter()
            .any(|path| path.starts_with(&source_root) || source_root.starts_with(path))
        {
            Some("closing")
        } else if registry
            .opening
            .get(&source_root)
            .is_some_and(|lock| lock.strong_count() > 0)
        {
            Some("opening")
        } else if registry.stores.get(&source_root).is_some_and(|cached| {
            Arc::strong_count(&cached.store) > 1 || !cached.store.is_exclusively_owned()
        }) {
            Some("borrowed")
        } else {
            None
        };
        if let Some(reason) = blocked {
            tracing::trace!(target: "meow_import_postprocess", stage = "sourceStoreCloseBlocked",
                generation = ?source_root.file_name(), reason, "generation close admission denied");
            return Ok(None);
        }
        registry.closing.insert(source_root.clone());
        (
            registry.stores.remove(&source_root),
            registry.retiring.get(&source_root).and_then(Weak::upgrade),
        )
    };
    let closing = ClosingMark {
        paths: vec![source_root.clone()],
    };
    drop(cached);
    if let Some(retiring) = retiring {
        tracing::trace!(target: "meow_import_postprocess", stage = "sourceStoreRetirementHandoff",
            generation = ?source_root.file_name(), "draining cache-owned generation before close");
        drop_retired_store(&retiring);
    }
    let Some(shared) = persistence_fjall::close_shared_source_stores_under(&source_root)
        .map_err(StorageRuntimeError::Source)?
    else {
        tracing::trace!(target: "meow_import_postprocess", stage = "sourceStoreCloseBlocked",
            generation = ?source_root.file_name(), reason = "shared", "generation close admission denied");
        return Ok(None);
    };
    Ok(Some(SourceStoreCloseGuard {
        root: source_root,
        _shared: shared,
        _sql: None,
        _closing: closing,
    }))
}

pub fn close_case_source_stores(
    case_root: &Path,
) -> Result<Option<SourceStoreCloseGuard>, StorageRuntimeError> {
    let case_root = canonicalize_or_resolve(case_root)?;
    close_source_directory(case_root, None)
}

fn canonicalize_or_resolve(path: &Path) -> Result<PathBuf, StorageRuntimeError> {
    persistence_fjall::canonicalize_or_resolve(path).map_err(StorageRuntimeError::Source)
}

fn remember_catalog(registry: &mut Registry, store: &SourceStore, last_used: u64) {
    let Some(base) = store.referenced_catalog() else {
        return;
    };
    let entry = registry
        .stores
        .entry(base.database().path().to_owned())
        .or_insert(CachedStore {
            store: base,
            last_used,
            catalog_base: true,
        });
    entry.last_used = last_used;
    entry.catalog_base = true;
}

fn take_idle_stores(registry: &mut Registry) -> Vec<Arc<RetiredStore>> {
    registry
        .retiring
        .retain(|_, store| store.strong_count() > 0);
    let count = registry
        .stores
        .len()
        .saturating_sub(MAX_CACHED_SOURCE_STORES);
    if count == 0 {
        return Vec::new();
    }
    let mut candidates = registry
        .stores
        .iter()
        .filter(|(path, cached)| {
            !registry.retiring.contains_key(*path)
                && Arc::strong_count(&cached.store) == 1
                && cached.store.is_exclusively_owned()
        })
        // Keep the live verified base ahead of transient overlays. Its proof
        // remains tied to the open engine, not to a path or a stale digest.
        .map(|(path, cached)| (cached.catalog_base, cached.last_used, path.clone()))
        .collect::<Vec<_>>();
    candidates.sort_unstable();
    candidates
        .into_iter()
        .take(count)
        .map(|(_, _, path)| retire_idle_store(registry, path))
        .collect()
}

fn retire_idle_store(registry: &mut Registry, path: PathBuf) -> Arc<RetiredStore> {
    let store = registry
        .stores
        .remove(&path)
        .expect("selected store exists");
    let retired = Arc::new(Mutex::new(Some(store)));
    registry.retiring.insert(path, Arc::downgrade(&retired));
    retired
}

/// Evict exclusively owned idle cached source stores under memory pressure.
/// Transient overlays are retired before catalog base stores, and all drops run
/// outside the global registry lock.
pub fn reclaim_idle_source_stores() -> usize {
    let Some(registry) = REGISTRY.get() else {
        return 0;
    };
    let retired = {
        let Ok(mut registry) = registry.lock() else {
            return 0;
        };
        registry
            .retiring
            .retain(|_, store| store.strong_count() > 0);
        let mut candidates = registry
            .stores
            .iter()
            .filter(|(path, cached)| {
                !registry.retiring.contains_key(*path)
                    && Arc::strong_count(&cached.store) == 1
                    && cached.store.is_exclusively_owned()
            })
            .map(|(path, cached)| (cached.catalog_base, cached.last_used, path.clone()))
            .collect::<Vec<_>>();
        candidates.sort_unstable();
        candidates
            .into_iter()
            .map(|(_, _, path)| retire_idle_store(&mut registry, path))
            .collect::<Vec<_>>()
    };
    let count = retired.len();
    drop_retired_stores(retired);
    count
}

#[cfg(test)]
#[path = "../../tests/unit/storage_registry.rs"]
mod tests;
