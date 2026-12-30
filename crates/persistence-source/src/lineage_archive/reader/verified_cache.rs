use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
};

#[derive(Default)]
pub(in crate::lineage_archive) struct VerifiedIndexCache {
    epoch: Cell<u64>,
    storage_keys: RefCell<HashSet<String>>,
}

impl VerifiedIndexCache {
    pub(in crate::lineage_archive) fn contains(&self, epoch: u64, storage_key: &str) -> bool {
        self.epoch.get() == epoch && self.storage_keys.borrow().contains(storage_key)
    }

    pub(in crate::lineage_archive) fn record(&self, epoch: u64, storage_key: &str) {
        let mut keys = self.storage_keys.borrow_mut();
        if self.epoch.replace(epoch) != epoch {
            keys.clear();
        }
        keys.insert(storage_key.to_owned());
    }
}
