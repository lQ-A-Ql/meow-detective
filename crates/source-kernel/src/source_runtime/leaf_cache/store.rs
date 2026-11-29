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

    pub(super) fn waiting(&self) -> usize {
        self.entries
            .values()
            .map(|entry| entry.flight.waiting())
            .sum()
    }

    fn evict(&mut self) -> bool {
        let oldest = self
            .entries
            .iter()
            .filter(|(_, entry)| !entry.flight.is_loading())
            .min_by_key(|(_, entry)| entry.accessed)
            .map(|(key, _)| key.clone());
        oldest.is_some_and(|key| self.entries.remove(&key).is_some())
    }
}

impl Inner {
    pub(super) fn lookup(
        &self,
        unit: &UnitKey,
        key: &LeafReadKey,
    ) -> Result<Lookup, LeafCacheError> {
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
            if !state.evict() {
                return Err(LeafCacheError::EntryLimit {
                    limit: self.limits.max_entries,
                });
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
        if state
            .entries
            .get(unit)
            .is_some_and(|entry| Arc::ptr_eq(&entry.flight, expected))
        {
            state.entries.remove(unit);
        }
        Ok(())
    }

    pub(super) fn invalidate(&self, id: &str) -> Result<usize, LeafCacheError> {
        self.invalidate_matching(|key| key.id() == id)
    }

    pub(super) fn invalidate_matching(
        &self,
        matches: impl Fn(&LeafReadKey) -> bool,
    ) -> Result<usize, LeafCacheError> {
        let mut state = self.state.lock().map_err(|_| LeafCacheError::Poisoned)?;
        let before = state.entries.len();
        state.entries.retain(|_, entry| {
            if matches(&entry.flight.key) {
                entry.flight.invalidate();
                false
            } else {
                true
            }
        });
        Ok(before - state.entries.len())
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
            match self.resident.acquire(request, None) {
                Ok(resident) => match self.process.acquire(request, None) {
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
        Ok(self
            .state
            .lock()
            .map_err(|_| LeafCacheError::Poisoned)?
            .evict())
    }
}
