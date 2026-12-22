use std::{collections::BTreeMap, sync::Arc};

use domain::structure::ByteRange;

use super::{
    flight::{Flight, Subscription},
    Inner, LeafCacheError, LeafReadKey, MemoryHold,
};
use crate::resource_budget::{ResourceError, Resources};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct UnitKey {
    id: String,
    range: ByteRange,
}

impl UnitKey {
    pub(super) fn new(key: &LeafReadKey, range: ByteRange) -> Self {
        Self {
            id: key.id().to_owned(),
            range,
        }
    }
}

struct Entry {
    flight: Arc<Flight>,
    accessed: u128,
}

#[derive(Default)]
pub(super) struct CacheState {
    entries: BTreeMap<UnitKey, Entry>,
    clock: u128,
}

pub(super) enum Lookup {
    Existing {
        flight: Arc<Flight>,
        cached: bool,
        subscription: Subscription,
    },
    Owner(Arc<Flight>),
}

impl CacheState {
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn loading(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.flight.is_loading())
            .count()
    }

    pub(super) fn retained_bytes(&self) -> (u64, u64) {
        self.entries
            .values()
            .fold((0u64, 0u64), |(indexed, idle), entry| {
                let (bytes, reclaimable) = entry.flight.retained_bytes();
                (
                    indexed.saturating_add(bytes),
                    idle.saturating_add(if reclaimable { bytes } else { 0 }),
                )
            })
    }

    pub(super) fn waiting(&self) -> usize {
        self.entries
            .values()
            .map(|entry| entry.flight.waiting())
            .sum()
    }

    fn evict(&mut self) -> Option<Entry> {
        let oldest = self
            .entries
            .iter()
            .filter(|(_, entry)| !entry.flight.is_loading())
            .min_by_key(|(_, entry)| entry.accessed)
            .map(|(key, _)| key.clone());
        oldest.and_then(|key| self.entries.remove(&key))
    }
}

impl Inner {
    pub(super) fn lookup(
        &self,
        unit: &UnitKey,
        key: &LeafReadKey,
    ) -> Result<Lookup, LeafCacheError> {
        // Declared before the guard: detached owners are always dropped after unlocking.
        let mut evicted = Vec::new();
        let mut state = self.state.lock().map_err(|_| LeafCacheError::Poisoned)?;
        state.clock = state
            .clock
            .checked_add(1)
            .ok_or(LeafCacheError::AccessCounterExhausted)?;
        let accessed = state.clock;
        if let Some(entry) = state.entries.get_mut(unit) {
            if entry.flight.key != *key {
                return Err(LeafCacheError::IdentityConflict);
            }
            entry.accessed = accessed;
            return Ok(Lookup::Existing {
                cached: !entry.flight.is_loading(),
                subscription: entry.flight.subscribe()?,
                flight: entry.flight.clone(),
            });
        }
        while state.entries.len() >= self.limits.max_entries {
            match state.evict() {
                Some(entry) => evicted.push(entry),
                None => {
                    return Err(LeafCacheError::EntryLimit {
                        limit: self.limits.max_entries,
                    })
                }
            }
        }
        let flight = Arc::new(Flight::new(key.clone()));
        state.entries.insert(
            unit.clone(),
            Entry {
                flight: flight.clone(),
                accessed,
            },
        );
        Ok(Lookup::Owner(flight))
    }

    pub(super) fn remove(
        &self,
        unit: &UnitKey,
        expected: &Arc<Flight>,
    ) -> Result<(), LeafCacheError> {
        let mut state = self.state.lock().map_err(|_| LeafCacheError::Poisoned)?;
        let removed = if state
            .entries
            .get(unit)
            .is_some_and(|entry| Arc::ptr_eq(&entry.flight, expected))
        {
            state.entries.remove(unit)
        } else {
            None
        };
        drop(state);
        drop(removed);
        Ok(())
    }

    pub(super) fn invalidate(&self, id: &str) -> Result<usize, LeafCacheError> {
        self.invalidate_matching(|key| key.id() == id)
    }

    pub(super) fn invalidate_matching(
        &self,
        matches: impl Fn(&LeafReadKey) -> bool,
    ) -> Result<usize, LeafCacheError> {
        let removed = {
            let mut state = self.state.lock().map_err(|_| LeafCacheError::Poisoned)?;
            let keys: Vec<_> = state
                .entries
                .iter()
                .filter(|(_, entry)| matches(&entry.flight.key))
                .map(|(key, _)| key.clone())
                .collect();
            keys.into_iter()
                .filter_map(|key| state.entries.remove(&key))
                .collect::<Vec<_>>()
        };
        for entry in &removed {
            entry.flight.invalidate();
        }
        Ok(removed.len())
    }

    pub(super) fn evict_idle(&self) -> Result<usize, LeafCacheError> {
        let removed = {
            let mut state = self.state.lock().map_err(|_| LeafCacheError::Poisoned)?;
            let keys: Vec<_> = state
                .entries
                .iter()
                .filter(|(_, entry)| !entry.flight.is_loading())
                .map(|(key, _)| key.clone())
                .collect();
            keys.into_iter()
                .filter_map(|key| state.entries.remove(&key))
                .collect::<Vec<_>>()
        };
        // No invalidation: already borrowed buffers remain valid and charged.
        Ok(removed.len())
    }

    pub(super) fn reserve(&self, bytes: u64) -> Result<MemoryHold, LeafCacheError> {
        if bytes > self.limits.max_bytes {
            return Err(LeafCacheError::UnitTooLarge {
                required: bytes,
                limit: self.limits.max_bytes,
            });
        }
        loop {
            let request = Resources {
                bytes,
                ..Default::default()
            };
            match self.resident.try_acquire(request, None) {
                Ok(resident) => match self.process.try_acquire(request, None) {
                    Ok(process) => {
                        return Ok(MemoryHold {
                            _resident: resident,
                            _process: process,
                        })
                    }
                    Err(error) => {
                        drop(resident);
                        if !matches!(error, ResourceError::Busy) || !self.evict_one()? {
                            return Err(error.into());
                        }
                    }
                },
                Err(error) => {
                    if !matches!(error, ResourceError::Busy) || !self.evict_one()? {
                        return Err(error.into());
                    }
                }
            }
        }
    }

    fn evict_one(&self) -> Result<bool, LeafCacheError> {
        let removed = self
            .state
            .lock()
            .map_err(|_| LeafCacheError::Poisoned)?
            .evict();
        Ok(removed.is_some())
    }
}
