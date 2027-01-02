use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

use super::ArchiveSeal;

#[derive(Default)]
pub(in crate::lineage_archive) struct VerifiedIndexCache {
    epoch: Cell<u64>,
    seals: RefCell<HashMap<String, (ArchiveSeal, bool)>>,
}

impl VerifiedIndexCache {
    pub(in crate::lineage_archive) fn contains(&self, epoch: u64, seal: &ArchiveSeal) -> bool {
        self.epoch.get() == epoch
            && self
                .seals
                .borrow()
                .get(&seal.storage_key)
                .is_some_and(|v| &v.0 == seal)
    }

    pub(in crate::lineage_archive) fn record(&self, epoch: u64, seal: &ArchiveSeal) {
        self.remember(epoch, seal, false);
    }

    pub(super) fn written(&self, epoch: u64, seal: &ArchiveSeal) -> bool {
        self.contains(epoch, seal) && self.seals.borrow()[&seal.storage_key].1
    }

    pub(super) fn remember(&self, epoch: u64, seal: &ArchiveSeal, written: bool) {
        let mut keys = self.seals.borrow_mut();
        if self.epoch.replace(epoch) != epoch {
            keys.clear();
        }
        keys.insert(seal.storage_key.clone(), (seal.clone(), written));
    }
}
