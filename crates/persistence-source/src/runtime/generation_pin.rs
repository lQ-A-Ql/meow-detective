use super::{
    generation::open_source_generation_read_only, ReadOnlySourceStorageHandle, StorageRuntimeError,
};
use persistence_fjall::{SourceReadSnapshot, SourceStore};
use rusqlite::Connection;
use std::{cell::RefCell, collections::HashMap, path::Path, rc::Rc, sync::Arc};

pub(crate) struct PinnedGeneration {
    pub(crate) store: Arc<SourceStore>,
    pub(crate) snapshot: SourceReadSnapshot,
    _handle: ReadOnlySourceStorageHandle,
}

pub struct SourceGenerationPin {
    key: usize,
    previous: Option<Rc<PinnedGeneration>>,
}

impl Drop for SourceGenerationPin {
    fn drop(&mut self) {
        PINS.with(|pins| {
            let mut pins = pins.borrow_mut();
            if let Some(previous) = self.previous.take() {
                pins.insert(self.key, previous);
            } else {
                pins.remove(&self.key);
            }
        });
    }
}

thread_local! {
    static PINS: RefCell<HashMap<usize, Rc<PinnedGeneration>>> =
        RefCell::new(HashMap::new());
}

pub fn pin_source_generation(
    connection: &Connection,
    case_root: &Path,
    source_id: &str,
    generation: &str,
) -> Result<SourceGenerationPin, StorageRuntimeError> {
    let handle = open_source_generation_read_only(case_root, source_id, generation)?;
    let store = Arc::new(handle.source_store().clone());
    let snapshot = store.database().read_snapshot();
    let key = connection as *const Connection as usize;
    let previous = PINS.with(|pins| {
        pins.borrow_mut().insert(
            key,
            Rc::new(PinnedGeneration {
                store,
                snapshot,
                _handle: handle,
            }),
        )
    });
    Ok(SourceGenerationPin { key, previous })
}

pub(crate) fn pinned_generation(connection: &Connection) -> Option<Rc<PinnedGeneration>> {
    let key = connection as *const Connection as usize;
    PINS.with(|pins| pins.borrow().get(&key).cloned())
}
