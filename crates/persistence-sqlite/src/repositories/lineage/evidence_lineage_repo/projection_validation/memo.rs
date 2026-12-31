use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::ValidationKey;

/// Bounded completed checks under a fixed receipt and projection authority.
/// Clear together with the authority on rollback or untracked database changes.
pub(super) struct ReceiptInputMemo {
    completed: BTreeSet<String>,
    order: VecDeque<String>,
    limit: usize,
    capacity_evictions: usize,
}

impl ReceiptInputMemo {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            completed: BTreeSet::new(),
            order: VecDeque::new(),
            limit,
            capacity_evictions: 0,
        }
    }

    pub(super) fn contains(&self, id: &str) -> bool {
        self.completed.contains(id)
    }

    pub(super) fn remember(&mut self, id: String) {
        if self.limit == 0 || !self.completed.insert(id.clone()) {
            return;
        }
        self.order.push_back(id);
        if self.completed.len() > self.limit {
            if let Some(expired) = self.order.pop_front() {
                self.completed.remove(&expired);
                self.capacity_evictions += 1;
            }
        }
    }

    pub(super) fn take_capacity_evictions(&mut self) -> usize {
        std::mem::take(&mut self.capacity_evictions)
    }

    pub(super) fn clear(&mut self) {
        self.completed.clear();
        self.order.clear();
    }
}

struct Entry {
    complete: bool,
    dependencies: BTreeSet<ValidationKey>,
    consumers: BTreeSet<ValidationKey>,
    ordinal: u64,
}

pub(super) struct ValidationMemo {
    entries: BTreeMap<ValidationKey, Entry>,
    order: BTreeMap<u64, ValidationKey>,
    relations: usize,
    ordinal: u64,
    max_entries: usize,
    max_relations: usize,
    capacity_evictions: usize,
}

impl ValidationMemo {
    pub(super) fn new(max_entries: usize, max_relations: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            order: BTreeMap::new(),
            relations: 0,
            ordinal: 0,
            max_entries,
            max_relations,
            capacity_evictions: 0,
        }
    }

    pub(super) fn contains(&self, key: &ValidationKey) -> bool {
        self.entries.get(key).is_some_and(|entry| entry.complete)
    }

    pub(super) fn take_capacity_evictions(&mut self) -> usize {
        std::mem::take(&mut self.capacity_evictions)
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.relations = 0;
    }

    pub(super) fn track(
        &mut self,
        key: ValidationKey,
        dependencies: BTreeSet<ValidationKey>,
    ) -> Option<u64> {
        let required = dependencies
            .iter()
            .cloned()
            .chain([key.clone()])
            .collect::<BTreeSet<_>>();
        if required.len() > self.max_entries || dependencies.len() > self.max_relations {
            self.invalidate(&key);
            return None;
        }
        loop {
            let added_entries = required
                .iter()
                .filter(|key| !self.entries.contains_key(*key))
                .count();
            let added_relations = dependencies
                .iter()
                .filter(|dependency| {
                    self.entries
                        .get(&key)
                        .is_none_or(|entry| !entry.dependencies.contains(*dependency))
                })
                .count();
            if self.entries.len() + added_entries <= self.max_entries
                && self.relations + added_relations <= self.max_relations
            {
                break;
            }
            let expired = self
                .order
                .values()
                .find(|key| !required.contains(*key))
                .cloned();
            let Some(expired) = expired else {
                self.invalidate(&key);
                return None;
            };
            self.invalidate(&expired);
            self.capacity_evictions += 1;
        }
        for reference in required {
            if !self.entries.contains_key(&reference) {
                let ordinal = self.ordinal;
                self.ordinal += 1;
                self.order.insert(ordinal, reference.clone());
                self.entries.insert(
                    reference,
                    Entry {
                        complete: false,
                        dependencies: BTreeSet::new(),
                        consumers: BTreeSet::new(),
                        ordinal,
                    },
                );
            }
        }
        for dependency in dependencies {
            if self
                .entries
                .get_mut(&key)
                .expect("tracked reference")
                .dependencies
                .insert(dependency.clone())
            {
                self.relations += 1;
                self.entries
                    .get_mut(&dependency)
                    .expect("tracked dependency")
                    .consumers
                    .insert(key.clone());
            }
        }
        Some(self.entries[&key].ordinal)
    }

    pub(super) fn complete(&mut self, key: &ValidationKey, ordinal: Option<u64>) {
        if let Some(entry) = self
            .entries
            .get_mut(key)
            .filter(|entry| Some(entry.ordinal) == ordinal)
        {
            entry.complete = true;
        }
    }

    pub(super) fn invalidate(&mut self, key: &ValidationKey) {
        let mut pending = vec![key.clone()];
        let mut affected = BTreeSet::new();
        while let Some(reference) = pending.pop() {
            if affected.insert(reference.clone()) {
                if let Some(entry) = self.entries.get(&reference) {
                    pending.extend(entry.consumers.iter().cloned());
                }
            }
        }
        for reference in affected {
            if let Some(entry) = self.entries.remove(&reference) {
                self.order.remove(&entry.ordinal);
                self.relations -= entry.dependencies.len();
                for dependency in entry.dependencies {
                    if let Some(entry) = self.entries.get_mut(&dependency) {
                        entry.consumers.remove(&reference);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/unit/repositories/evidence_lineage_repo/validation_memo.rs"]
mod tests;
