use std::collections::{BTreeMap, BTreeSet};

use super::{
    require_capacity, require_limit, require_text, BindingPrerequisite, CapabilityEntry, Frontier,
    FrontierError, FrontierResource,
};

#[derive(Debug)]
pub(crate) struct CapabilityIndex {
    entry_limit: usize,
    role_limit: usize,
    role_count: usize,
    entries: BTreeMap<String, CapabilityEntry>,
    published: BTreeSet<String>,
    by_prerequisite: BTreeMap<BindingPrerequisite, BTreeSet<String>>,
}

pub(crate) struct PreparedCapabilityBatch<'a> {
    index: &'a mut CapabilityIndex,
    frontier: &'a mut Frontier,
    entries: Vec<(CapabilityEntry, bool)>,
    discover: bool,
}

impl PreparedCapabilityBatch<'_> {
    /// Consumes the exclusively reserved batch after its durable commit succeeds.
    pub fn publish(self) -> Vec<String> {
        let mut ids = Vec::with_capacity(self.entries.len());
        for (entry, enqueue) in self.entries {
            let id = entry.capability.id.clone();
            if !self.index.entries.contains_key(&id) {
                self.index.insert_entry(entry);
            }
            if self.discover {
                self.index.published.insert(id.clone());
            }
            if enqueue {
                self.frontier.enqueue(id.clone());
            }
            ids.push(id);
        }
        ids
    }
}

impl CapabilityIndex {
    pub fn with_limits(entry_limit: usize, role_limit: usize) -> Result<Self, FrontierError> {
        require_limit(entry_limit, FrontierResource::CapabilityEntries)?;
        require_limit(role_limit, FrontierResource::CapabilityRoles)?;
        Ok(Self {
            entry_limit,
            role_limit,
            role_count: 0,
            entries: BTreeMap::new(),
            published: BTreeSet::new(),
            by_prerequisite: BTreeMap::new(),
        })
    }

    /// Validates once and reserves exclusive access without changing either collection.
    pub fn prepare_batch<'a>(
        &'a mut self,
        entries: &[CapabilityEntry],
        frontier: &'a mut Frontier,
    ) -> Result<PreparedCapabilityBatch<'a>, FrontierError> {
        self.prepare(entries, frontier, true)
    }

    pub(in crate::structure_runtime) fn restore_metadata(
        &mut self,
        entries: &[CapabilityEntry],
        frontier: &mut Frontier,
    ) -> Result<(), FrontierError> {
        self.prepare(entries, frontier, false)?.publish();
        Ok(())
    }

    fn prepare<'a>(
        &'a mut self,
        entries: &[CapabilityEntry],
        frontier: &'a mut Frontier,
        discover: bool,
    ) -> Result<PreparedCapabilityBatch<'a>, FrontierError> {
        let mut staged = BTreeMap::<&str, &CapabilityEntry>::new();
        let mut added = Vec::new();
        let mut entry_count = self.entries.len();
        let mut role_count = self.role_count;
        let mut queued_count = frontier.queue.len();
        for entry in entries {
            if let Some(existing) = staged.get(entry.capability.id.as_str()) {
                if *existing != entry {
                    return Err(FrontierError::CapabilityConflict);
                }
                continue;
            }
            let existing = self.entries.get(&entry.capability.id);
            if let Some(existing) = existing {
                if existing != entry {
                    return Err(FrontierError::CapabilityConflict);
                }
                if !discover || self.published.contains(&entry.capability.id) {
                    continue;
                }
            }
            entry.validate()?;
            if existing.is_none() {
                require_capacity(
                    entry_count,
                    1,
                    self.entry_limit,
                    FrontierResource::CapabilityEntries,
                )?;
                require_capacity(
                    role_count,
                    entry.native_roles.len(),
                    self.role_limit,
                    FrontierResource::CapabilityRoles,
                )?;
                entry_count += 1;
                role_count += entry.native_roles.len();
            }
            let enqueue = discover && !frontier.queued.contains(&entry.capability.id);
            if enqueue {
                require_capacity(
                    queued_count,
                    1,
                    frontier.limit,
                    FrontierResource::QueuedCapabilities,
                )?;
                queued_count += 1;
            }
            staged.insert(&entry.capability.id, entry);
            added.push((entry.clone(), enqueue));
        }
        Ok(PreparedCapabilityBatch {
            index: self,
            frontier,
            entries: added,
            discover,
        })
    }

    pub fn get(&self, id: &str) -> Result<Option<&CapabilityEntry>, FrontierError> {
        require_text(id, "capability_id")?;
        Ok(self.entries.get(id))
    }

    pub fn matching(
        &self,
        prerequisite: &BindingPrerequisite,
    ) -> Result<Vec<&CapabilityEntry>, FrontierError> {
        prerequisite.validate()?;
        let Some(ids) = self.by_prerequisite.get(prerequisite) else {
            return Ok(Vec::new());
        };
        Ok(ids
            .iter()
            .map(|id| {
                self.entries
                    .get(id)
                    .expect("capability role index references an absent entry")
            })
            .collect())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub(in crate::structure_runtime) fn remove(&mut self, id: &str) {
        let Some(entry) = self.entries.remove(id) else {
            return;
        };
        self.published.remove(id);
        for prerequisite in entry.prerequisites() {
            let ids = self
                .by_prerequisite
                .get_mut(&prerequisite)
                .expect("capability prerequisite index is absent");
            assert!(ids.remove(id), "capability prerequisite index diverged");
            if ids.is_empty() {
                self.by_prerequisite.remove(&prerequisite);
            }
        }
        self.role_count -= entry.native_roles.len();
    }

    pub(in crate::structure_runtime) fn entries(&self) -> impl Iterator<Item = &CapabilityEntry> {
        self.entries.values()
    }

    fn insert_entry(&mut self, entry: CapabilityEntry) {
        let id = entry.capability.id.clone();
        for prerequisite in entry.prerequisites() {
            assert!(
                self.by_prerequisite
                    .entry(prerequisite)
                    .or_default()
                    .insert(id.clone()),
                "duplicate capability role association"
            );
        }
        self.role_count += entry.native_roles.len();
        assert!(
            self.entries.insert(id, entry).is_none(),
            "duplicate immutable capability"
        );
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/structure_capability_index_helpers.rs"]
mod tests;
