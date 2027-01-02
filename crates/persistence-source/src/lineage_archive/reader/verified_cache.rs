use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use super::super::history::HistoryKeys;
use super::verification::demand::TargetDemand;
use super::ArchiveSeal;

pub(super) struct CachedSeal {
    seal: ArchiveSeal,
    written: bool,
    pub(super) filter: Option<Rc<HistoryKeys>>,
    targets: Option<TargetDemand>,
}

#[derive(Default)]
pub(in crate::lineage_archive) struct VerifiedIndexCache {
    epoch: Cell<u64>,
    seals: RefCell<HashMap<String, CachedSeal>>,
}

impl VerifiedIndexCache {
    pub(in crate::lineage_archive) fn contains(&self, epoch: u64, seal: &ArchiveSeal) -> bool {
        self.epoch.get() == epoch
            && self
                .seals
                .borrow()
                .get(&seal.storage_key)
                .is_some_and(|v| &v.seal == seal)
    }

    pub(in crate::lineage_archive) fn filter(
        &self,
        epoch: u64,
        seal: &ArchiveSeal,
    ) -> Option<Rc<HistoryKeys>> {
        if self.epoch.get() != epoch {
            return None;
        }
        self.seals
            .borrow()
            .get(&seal.storage_key)
            .filter(|v| &v.seal == seal)
            .and_then(|v| v.filter.clone())
    }

    pub(in crate::lineage_archive) fn record(
        &self,
        epoch: u64,
        seal: &ArchiveSeal,
        filter: Option<Rc<HistoryKeys>>,
    ) {
        self.remember(epoch, seal, false, filter, None);
    }

    /// One-shot consumption of fresh writer handoff (`written` + typed `TargetDemand`).
    /// Prevents reusing a one-time handoff across separate verification invocations.
    pub(super) fn take_written_handoff(
        &self,
        epoch: u64,
        seal: &ArchiveSeal,
    ) -> (bool, Option<TargetDemand>) {
        if self.epoch.get() != epoch {
            return (false, None);
        }
        let mut seals = self.seals.borrow_mut();
        let Some(entry) = seals.get_mut(&seal.storage_key).filter(|v| &v.seal == seal) else {
            return (false, None);
        };
        let written = std::mem::take(&mut entry.written);
        let targets = entry.targets.take();
        (written, targets)
    }

    pub(super) fn remember(
        &self,
        epoch: u64,
        seal: &ArchiveSeal,
        written: bool,
        filter: Option<Rc<HistoryKeys>>,
        targets: Option<TargetDemand>,
    ) {
        let mut keys = self.seals.borrow_mut();
        if self.epoch.replace(epoch) != epoch {
            keys.clear();
        }
        let next_filter = filter.or_else(|| {
            keys.get(&seal.storage_key)
                .filter(|v| &v.seal == seal)
                .and_then(|v| v.filter.clone())
        });
        keys.insert(
            seal.storage_key.clone(),
            CachedSeal {
                seal: seal.clone(),
                written,
                filter: next_filter,
                targets,
            },
        );
    }
}
