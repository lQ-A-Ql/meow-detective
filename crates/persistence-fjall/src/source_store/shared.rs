use super::SourceStore;
use crate::{
    database::{DatabaseCloseSignal, DatabaseState, SourceDatabase},
    DatabaseConfig, FjallStorageError, Result,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
};

#[derive(Default)]
struct SharedStores {
    stores: HashMap<PathBuf, SharedStore>,
    opening: HashMap<PathBuf, Weak<Mutex<()>>>,
    closing: HashSet<PathBuf>,
}

#[derive(Clone)]
struct SharedStore {
    database: Weak<DatabaseState>,
    close: Arc<DatabaseCloseSignal>,
}

impl SharedStore {
    fn new(store: &SourceStore) -> Self {
        Self::from_database(store.database())
    }

    fn from_database(database: &SourceDatabase) -> Self {
        Self {
            database: Arc::downgrade(&database.inner),
            close: database.inner.close.signal(),
        }
    }

    fn upgrade(&self) -> Result<Option<Arc<DatabaseState>>> {
        let database = self.database.upgrade();
        if database.is_none() {
            self.close.wait()?;
        }
        Ok(database)
    }
}

static SHARED_STORES: OnceLock<Mutex<SharedStores>> = OnceLock::new();

pub struct SharedSourceStoreCloseGuard {
    prefix: PathBuf,
}

impl Drop for SharedSourceStoreCloseGuard {
    fn drop(&mut self) {
        if let Some(registry) = SHARED_STORES.get() {
            if let Ok(mut registry) = registry.lock() {
                registry.closing.remove(&self.prefix);
            }
        }
    }
}

/// Blocks shared opens under the source directory when no shared database or snapshot is live.
/// The source directory need not exist; admission never creates or reads a database.
pub fn close_shared_source_stores_under(
    path: &Path,
) -> Result<Option<SharedSourceStoreCloseGuard>> {
    let prefix = canonicalize_or_resolve(path)?;
    let mut registry = SHARED_STORES
        .get_or_init(|| Mutex::new(SharedStores::default()))
        .lock()
        .map_err(|_| FjallStorageError::LockPoisoned)?;
    if registry
        .closing
        .iter()
        .any(|closed| is_within(&prefix, closed) || is_within(closed, &prefix))
        || registry
            .stores
            .iter()
            .any(|(path, store)| is_within(path, &prefix) && store.database.strong_count() > 0)
        || registry
            .opening
            .iter()
            .any(|(path, opening)| is_within(path, &prefix) && opening.strong_count() > 0)
    {
        return Ok(None);
    }
    let closing = registry
        .stores
        .iter()
        .filter(|(path, _)| is_within(path, &prefix))
        .map(|(_, store)| Arc::clone(&store.close))
        .collect::<Vec<_>>();
    registry.closing.insert(prefix.clone());
    drop(registry);
    let guard = SharedSourceStoreCloseGuard { prefix };
    for signal in closing {
        signal.wait()?;
    }
    Ok(Some(guard))
}

/// Shares the database owner and serializes opening against source retirement.
pub fn open_shared_source_store(
    path: impl AsRef<Path>,
    config: DatabaseConfig,
) -> Result<Arc<SourceStore>> {
    let resolved = canonicalize_or_resolve(path.as_ref())?;
    let catalog = crate::source_generation::catalog_reference::open(&resolved, config.clone())?;
    let registry = SHARED_STORES.get_or_init(|| Mutex::new(SharedStores::default()));
    let opening = {
        let mut registry = registry
            .lock()
            .map_err(|_| FjallStorageError::LockPoisoned)?;
        reject_closed(&registry, &resolved)?;
        prune(&mut registry);
        if let Some(opening) = registry.opening.get(&resolved).and_then(Weak::upgrade) {
            opening
        } else {
            let opening = Arc::new(Mutex::new(()));
            registry
                .opening
                .insert(resolved.clone(), Arc::downgrade(&opening));
            opening
        }
    };
    let _permit = opening
        .lock()
        .map_err(|_| FjallStorageError::LockPoisoned)?;
    let cached = {
        let registry = registry
            .lock()
            .map_err(|_| FjallStorageError::LockPoisoned)?;
        reject_closed(&registry, &resolved)?;
        registry.stores.get(&resolved).cloned()
    };
    if let Some(store) = cached.map(|cached| cached.upgrade()).transpose()?.flatten() {
        return Ok(Arc::new(SourceStore {
            database: SourceDatabase { inner: store },
        }));
    }
    std::fs::create_dir_all(&resolved)?;
    let path = std::fs::canonicalize(resolved)?;
    let store = Arc::new(SourceStore {
        database: SourceDatabase::open_with_catalog(&path, config, catalog)?,
    });
    registry
        .lock()
        .map_err(|_| FjallStorageError::LockPoisoned)?
        .stores
        .insert(path, SharedStore::new(&store));
    Ok(store)
}

pub(crate) fn register_existing(store: &SourceDatabase) -> Result<()> {
    let path = store.path().to_owned();
    let mut registry = SHARED_STORES
        .get_or_init(|| Mutex::new(SharedStores::default()))
        .lock()
        .map_err(|_| FjallStorageError::LockPoisoned)?;
    reject_closed(&registry, &path)?;
    if let Some(existing) = registry
        .stores
        .get(&path)
        .and_then(|store| store.database.upgrade())
    {
        if !Arc::ptr_eq(&existing, &store.inner) {
            return Err(FjallStorageError::StorageLocked { path });
        }
    }
    registry
        .stores
        .insert(path, SharedStore::from_database(store));
    Ok(())
}

fn prune(registry: &mut SharedStores) {
    registry
        .opening
        .retain(|_, opening| opening.strong_count() > 0);
    registry
        .stores
        .retain(|_, store| store.database.strong_count() > 0 || !store.close.is_completed());
}

fn reject_closed(registry: &SharedStores, path: &Path) -> Result<()> {
    if registry
        .closing
        .iter()
        .any(|prefix| is_within(path, prefix))
    {
        return Err(FjallStorageError::StorageLocked {
            path: path.to_owned(),
        });
    }
    Ok(())
}

fn is_within(path: &Path, prefix: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut actual = path.components();
        for expected in prefix.components() {
            let Some(component) = actual.next() else {
                return false;
            };
            if !component
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&expected.as_os_str().to_string_lossy())
            {
                return false;
            }
        }
        true
    }
    #[cfg(not(windows))]
    {
        path.starts_with(prefix)
    }
}

pub fn canonicalize_or_resolve(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() {
        return canonicalize_or_resolve(&std::env::current_dir()?.join(path));
    }
    match std::fs::canonicalize(path) {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let parent = path
                .parent()
                .ok_or_else(|| FjallStorageError::InvalidBuildPath(path.display().to_string()))?;
            let name = path
                .file_name()
                .ok_or_else(|| FjallStorageError::InvalidBuildPath(path.display().to_string()))?;
            Ok(canonicalize_or_resolve(parent)?.join(name))
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/shared_source_lifecycle.rs"]
mod tests;
