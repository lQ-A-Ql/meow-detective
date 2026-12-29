use persistence_fjall::{SourceReadSnapshot, SourceStore};
use std::collections::HashSet;

#[derive(Default)]
pub(in crate::lineage_archive) struct VerifiedIndexCache {
    epoch: u64,
    storage_keys: HashSet<String>,
}

impl VerifiedIndexCache {
    pub(in crate::lineage_archive) fn contains(&self, epoch: u64, storage_key: &str) -> bool {
        self.epoch == epoch && self.storage_keys.contains(storage_key)
    }

    pub(in crate::lineage_archive) fn record(&mut self, epoch: u64, storage_key: &str) {
        if self.epoch != epoch {
            self.storage_keys.clear();
            self.epoch = epoch;
        }
        self.storage_keys.insert(storage_key.to_owned());
    }
}

pub(in crate::lineage_archive) fn stable_snapshot(
    store: &SourceStore,
) -> (Option<u64>, SourceReadSnapshot) {
    let mut attempt = 0;
    loop {
        let before = store.database().meta_mutation_epoch();
        let snapshot = store.database().read_snapshot();
        let after = store.database().meta_mutation_epoch();
        if before == after || attempt >= 2 {
            return ((before == after).then_some(before), snapshot);
        }
        attempt += 1;
    }
}
