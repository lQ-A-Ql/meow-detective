//! Whole verified-unit sharing. Callers supply native verification and live-source validation.
mod control;
mod flight;
mod global;
mod store;

use std::{
    io,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};

use domain::structure::ByteRange;
use sha2::{Digest, Sha256};

use crate::resource_budget::{global_pool, ResourceError, ResourcePermit, ResourcePool, Resources};

use super::leaf_schedule::LeafReadKey;
pub use control::LeafLoadControl;
use flight::{check_active, FlightOwner};
pub use global::global_leaf_cache;
use store::{CacheState, Lookup, UnitKey};

#[derive(Debug, Clone, Copy)]
pub struct LeafCacheLimits {
    /// Retained buffer allocation bytes, including buffers borrowed after eviction.
    pub max_bytes: u64,
    /// Indexed loading and completed units combined.
    pub max_entries: usize,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum LeafCacheError {
    #[error("leaf cache limits must be nonzero")]
    InvalidLimits,
    #[error("a verified leaf unit must be nonempty")]
    EmptyUnit,
    #[error("leaf unit requires {required} bytes, cache limit is {limit}")]
    UnitTooLarge { required: u64, limit: u64 },
    #[error("leaf witness contains {required} text bytes, cache input limit is {limit}")]
    WitnessTooLarge { required: u64, limit: u64 },
    #[error("leaf witness byte count overflows")]
    WitnessSizeOverflow,
    #[error("leaf cache has no reclaimable entry within its {limit}-entry limit")]
    EntryLimit { limit: usize },
    #[error("leaf cache consumer cancelled")]
    Cancelled,
    #[error("all consumers of the shared leaf load have cancelled or expired")]
    AllConsumersCancelled,
    #[error("leaf cache consumer deadline expired")]
    DeadlineExceeded,
    #[error("loaded leaf length is {actual}, required verified-unit length is {expected}")]
    LengthMismatch { expected: u64, actual: u64 },
    #[error("leaf unit was explicitly invalidated")]
    Invalidated,
    #[error("leaf loader terminated without completing the shared unit")]
    LoadAborted,
    #[error("leaf cache synchronization is poisoned")]
    Poisoned,
    #[error("leaf identity digest conflicts with its immutable fields")]
    IdentityConflict,
    #[error("leaf cache access counter is exhausted")]
    AccessCounterExhausted,
    #[error("leaf cache statistics counter is exhausted")]
    StatisticsCounterExhausted,
    #[error("leaf cache clear requires a nonempty case/source identity")]
    InvalidScope,
    #[error("{0}")]
    Io(#[source] Arc<io::Error>),
    #[error("{0}")]
    Resource(#[source] Arc<ResourceError>),
}

impl From<io::Error> for LeafCacheError {
    fn from(error: io::Error) -> Self {
        Self::Io(Arc::new(error))
    }
}

impl From<ResourceError> for LeafCacheError {
    fn from(error: ResourceError) -> Self {
        Self::Resource(Arc::new(error))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafUnitWitness {
    pub key: LeafReadKey,
    pub verified_unit_range: ByteRange,
    /// Digest of the entire returned unit; native verification remains the loader's duty.
    pub content_sha256: String,
}

pub struct VerifiedLeafBuffer {
    bytes: Vec<u8>,
    witness: LeafUnitWitness,
    _memory: Vec<MemoryHold>,
}

impl VerifiedLeafBuffer {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn witness(&self) -> &LeafUnitWitness {
        &self.witness
    }
}

impl std::fmt::Debug for VerifiedLeafBuffer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("VerifiedLeafBuffer")
            .field("length", &self.bytes.len())
            .field("witness", &self.witness)
            .finish()
    }
}

struct MemoryHold {
    _resident: ResourcePermit,
    _process: ResourcePermit,
}

#[derive(Clone)]
pub struct LeafCache {
    inner: Arc<Inner>,
}

struct Inner {
    limits: LeafCacheLimits,
    state: Mutex<CacheState>,
    resident: ResourcePool,
    process: ResourcePool,
    loader_calls: AtomicU64,
    cache_hits: AtomicU64,
    shared_waits: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeafCacheSnapshot {
    pub entries: usize,
    pub loading: usize,
    pub waiting: usize,
    /// Includes borrowed buffers and reservations for units being loaded.
    pub resident_bytes: u64,
    /// Completed buffers still present in the index; overlaps resident_bytes.
    pub indexed_bytes: u64,
    /// Indexed, completed buffer bytes without a borrower at this snapshot.
    pub reclaimable_bytes: u64,
    /// Resident bytes not immediately reclaimable: loading or borrowed, including evicted buffers.
    /// These categories describe the one allocation and must not be summed as RAM.
    pub pinned_bytes: u64,
    pub loader_calls: u64,
    pub cache_hits: u64,
    pub shared_waits: u64,
}

impl LeafCache {
    pub fn new(limits: LeafCacheLimits) -> Result<Self, LeafCacheError> {
        Self::with_resource_pool(limits, global_pool().clone())
    }

    pub fn with_resource_pool(
        limits: LeafCacheLimits,
        process: ResourcePool,
    ) -> Result<Self, LeafCacheError> {
        if limits.max_bytes == 0 || limits.max_entries == 0 {
            return Err(LeafCacheError::InvalidLimits);
        }
        let inner = Arc::new(Inner {
            limits,
            state: Mutex::new(CacheState::default()),
            resident: ResourcePool::new(Resources {
                bytes: limits.max_bytes,
                ..Default::default()
            }),
            process,
            loader_calls: AtomicU64::new(0),
            cache_hits: AtomicU64::new(0),
            shared_waits: AtomicU64::new(0),
        });
        crate::resource_budget::register_reclaimer(inner.clone());
        Ok(Self { inner })
    }

    /// `validate` checks the shared immutable source, without consumer cancellation.
    /// `load` reads and verifies this whole native unit and owns its transient allocations.
    /// Only the elected caller runs `load`; its cancellation never cancels other consumers.
    pub fn fetch<V, L>(
        &self,
        key: &LeafReadKey,
        verified_unit_range: ByteRange,
        consumer_cancel: &AtomicBool,
        deadline_unix_ms: Option<u64>,
        validate: V,
        load: L,
    ) -> Result<Arc<VerifiedLeafBuffer>, LeafCacheError>
    where
        V: Fn() -> io::Result<()>,
        L: FnOnce(&LeafLoadControl<'_>) -> io::Result<Vec<u8>>,
    {
        check_active(consumer_cancel, deadline_unix_ms)?;
        self.validate_unit(key, verified_unit_range)?;
        validate()?;
        check_active(consumer_cancel, deadline_unix_ms)?;
        let unit = UnitKey::new(key, verified_unit_range);
        let lookup = self.inner.lookup(&unit, key)?;
        let (buffer, flight, cached) = match lookup {
            Lookup::Existing {
                flight,
                cached,
                subscription,
            } => {
                let _subscription = subscription;
                if !cached {
                    increment(&self.inner.shared_waits)?;
                }
                let buffer = flight.wait(consumer_cancel, deadline_unix_ms)?;
                flight.require_valid()?;
                (buffer, flight, cached)
            }
            Lookup::Owner(flight) => {
                let control = LeafLoadControl::new(&flight, consumer_cancel, deadline_unix_ms);
                let loaded = self.load_unit(
                    FlightOwner::new(self.inner.clone(), unit, flight.clone()),
                    key,
                    verified_unit_range,
                    &validate,
                    load,
                    &control,
                );
                check_active(consumer_cancel, deadline_unix_ms)?;
                let buffer = loaded?;
                (buffer, flight, false)
            }
        };
        check_active(consumer_cancel, deadline_unix_ms)?;
        validate()?;
        check_active(consumer_cancel, deadline_unix_ms)?;
        flight.require_valid()?;
        if cached {
            increment(&self.inner.cache_hits)?;
        }
        Ok(buffer)
    }

    pub fn invalidate_key(&self, key: &LeafReadKey) -> Result<usize, LeafCacheError> {
        self.inner.invalidate(key.id())
    }

    /// Reads and verifies one native unit directly, without consulting or
    /// populating the shared cache.
    pub fn fetch_fresh<V, L>(
        &self,
        key: &LeafReadKey,
        verified_unit_range: ByteRange,
        consumer_cancel: &AtomicBool,
        deadline_unix_ms: Option<u64>,
        validate: V,
        load: L,
    ) -> Result<Arc<VerifiedLeafBuffer>, LeafCacheError>
    where
        V: Fn() -> io::Result<()>,
        L: FnOnce(&AtomicBool) -> io::Result<Vec<u8>>,
    {
        check_active(consumer_cancel, deadline_unix_ms)?;
        self.validate_unit(key, verified_unit_range)?;
        validate()?;
        let mut memory = vec![self.inner.reserve(verified_unit_range.length())?];
        increment(&self.inner.loader_calls)?;
        let bytes = load(consumer_cancel)?;
        if bytes.len() as u64 != verified_unit_range.length() {
            return Err(LeafCacheError::LengthMismatch {
                expected: verified_unit_range.length(),
                actual: bytes.len() as u64,
            });
        }
        let capacity = bytes.capacity() as u64;
        if capacity > self.inner.limits.max_bytes {
            return Err(LeafCacheError::UnitTooLarge {
                required: capacity,
                limit: self.inner.limits.max_bytes,
            });
        }
        if capacity > verified_unit_range.length() {
            memory.push(
                self.inner
                    .reserve(capacity - verified_unit_range.length())?,
            );
        }
        validate()?;
        check_active(consumer_cancel, deadline_unix_ms)?;
        Ok(Arc::new(VerifiedLeafBuffer {
            witness: LeafUnitWitness {
                key: key.clone(),
                verified_unit_range,
                content_sha256: hex::encode(Sha256::digest(&bytes)),
            },
            bytes,
            _memory: memory,
        }))
    }

    pub fn clear_key(
        &self,
        case_id: &str,
        source_id: Option<&str>,
    ) -> Result<usize, LeafCacheError> {
        if case_id.trim().is_empty() || source_id.is_some_and(|id| id.trim().is_empty()) {
            return Err(LeafCacheError::InvalidScope);
        }
        self.inner.invalidate_matching(|key| {
            let identity = key.identity();
            identity.case_id.0 == case_id
                && source_id.is_none_or(|source| {
                    identity.source_revision.source_id == source
                        || identity.backing.capture.source.source_id == source
                })
        })
    }

    /// Drop completed index owners without revoking borrowed buffers or sources.
    pub fn evict_idle(&self) -> Result<usize, LeafCacheError> {
        self.inner.evict_idle()
    }

    pub fn snapshot(&self) -> Result<LeafCacheSnapshot, LeafCacheError> {
        let state = self
            .inner
            .state
            .lock()
            .map_err(|_| LeafCacheError::Poisoned)?;
        let resident_bytes = self.inner.resident.snapshot().0.bytes;
        let (indexed_bytes, reclaimable_bytes) = state.retained_bytes();
        Ok(LeafCacheSnapshot {
            indexed_bytes,
            reclaimable_bytes,
            pinned_bytes: resident_bytes.saturating_sub(reclaimable_bytes),
            entries: state.len(),
            loading: state.loading(),
            waiting: state.waiting(),
            resident_bytes,
            loader_calls: self.inner.loader_calls.load(Ordering::Acquire),
            cache_hits: self.inner.cache_hits.load(Ordering::Acquire),
            shared_waits: self.inner.shared_waits.load(Ordering::Acquire),
        })
    }

    fn validate_unit(&self, key: &LeafReadKey, range: ByteRange) -> Result<(), LeafCacheError> {
        if range.is_empty() {
            return Err(LeafCacheError::EmptyUnit);
        }
        if range.length() > self.inner.limits.max_bytes {
            return Err(LeafCacheError::UnitTooLarge {
                required: range.length(),
                limit: self.inner.limits.max_bytes,
            });
        }
        let identity = key.identity();
        let fields = [
            key.id(),
            &identity.case_id.0,
            &identity.backing.capture.source.case_id,
            &identity.backing.capture.source.source_id,
            identity.backing.capture.acquisition_id.as_str(),
            &identity.backing.instance_id,
            identity
                .backing
                .content_manifest_blake3
                .as_deref()
                .unwrap_or(""),
            &identity.backing.change_token,
            &identity.source_revision.case_id,
            &identity.source_revision.source_id,
            identity.file_version.as_deref().unwrap_or(""),
            &identity.transform_identity,
            &identity.verification_unit,
            &identity.version_witness_blake3,
            &identity.policy_version,
        ];
        let required = fields
            .iter()
            .try_fold(0u64, |total, field| total.checked_add(field.len() as u64))
            .ok_or(LeafCacheError::WitnessSizeOverflow)?;
        if required > self.inner.limits.max_bytes {
            return Err(LeafCacheError::WitnessTooLarge {
                required,
                limit: self.inner.limits.max_bytes,
            });
        }
        Ok(())
    }

    fn load_unit<V, L>(
        &self,
        mut owner: FlightOwner,
        key: &LeafReadKey,
        range: ByteRange,
        validate: &V,
        load: L,
        control: &LeafLoadControl<'_>,
    ) -> Result<Arc<VerifiedLeafBuffer>, LeafCacheError>
    where
        V: Fn() -> io::Result<()>,
        L: FnOnce(&LeafLoadControl<'_>) -> io::Result<Vec<u8>>,
    {
        let result = (|| {
            let mut memory = vec![self.inner.reserve(range.length())?];
            validate()?;
            control.check_active()?;
            increment(&self.inner.loader_calls)?;
            let bytes = load(control)?;
            if bytes.len() as u64 != range.length() {
                return Err(LeafCacheError::LengthMismatch {
                    expected: range.length(),
                    actual: bytes.len() as u64,
                });
            }
            let capacity = bytes.capacity() as u64;
            if capacity > self.inner.limits.max_bytes {
                return Err(LeafCacheError::UnitTooLarge {
                    required: capacity,
                    limit: self.inner.limits.max_bytes,
                });
            }
            if capacity > range.length() {
                memory.push(self.inner.reserve(capacity - range.length())?);
            }
            validate()?;
            control.check_active()?;
            let content_sha256 = hex::encode(Sha256::digest(&bytes));
            Ok(Arc::new(VerifiedLeafBuffer {
                bytes,
                witness: LeafUnitWitness {
                    key: key.clone(),
                    verified_unit_range: range,
                    content_sha256,
                },
                _memory: memory,
            }))
        })();
        owner.finish(result)
    }
}

fn increment(counter: &AtomicU64) -> Result<(), LeafCacheError> {
    counter
        .try_update(Ordering::AcqRel, Ordering::Acquire, |value| {
            value.checked_add(1)
        })
        .map(|_| ())
        .map_err(|_| LeafCacheError::StatisticsCounterExhausted)
}

impl crate::resource_budget::PressureReclaimer for Inner {
    fn reclaim_idle(&self) {
        let _ = self.evict_idle();
    }
}
