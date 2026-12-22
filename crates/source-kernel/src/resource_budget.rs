//! Process-wide admission for estimated resident allocations and finite resources.
use std::error::Error;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MIB: u64 = 1024 * 1024;
pub const GLOBAL_BYTES: u64 = 1536 * MIB;
mod hierarchy;
mod host;
mod memory_charge;
mod notification;
mod profile;
mod scope;
mod vector;
pub use domain::structure::ResourceKind;
pub(crate) use host::reclaim_idle;
pub use host::{host_memory_snapshot, HostMemorySnapshot};
pub use host::{register_reclaimer, PressureReclaimer};
pub use memory_charge::MemoryCharge;
pub use notification::ResourceChange;
pub use profile::{
    configure_process_profile, configured_process_resource_policy, default_resource_profile,
    process_resource_policy, validate_process_profile, ProcessResourcePolicy, ProfileError,
    ResourceProfile,
};
pub use scope::{current_pool, ResourceScope};
pub use vector::Resources;

const ANALYSIS_WORKER_MEMORY_RESERVATION_MB: u64 = 192;

/// CPU capacity available to bounded worker pools.
pub fn default_cpu_budget() -> usize {
    if let Some(cap) = cpu_capacity_override() {
        return cap.max(1);
    }
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .max(1)
}

fn cpu_capacity_override() -> Option<usize> {
    std::env::var("FORENSICS_TEST_CPU_CAPACITY")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
}

/// Bounded analysis worker count for the current CPU capacity.
pub fn resolve_analysis_worker_count(max_analysis_workers: Option<usize>) -> usize {
    resolve_requested(max_analysis_workers, default_cpu_budget())
}

/// Resolve analysis workers against both CPU capacity and the process RSS
/// soft limit. A worker is given a conservative memory reservation so a small
/// CPU increase cannot turn into an unbounded peak when several content files
/// are processed at once. A zero RSS/limit keeps deterministic callers from
/// being throttled when the platform cannot provide memory telemetry.
pub fn resolve_analysis_worker_count_for_memory(
    max_analysis_workers: Option<usize>,
    rss_mb: u64,
    memory_soft_limit_mb: u64,
) -> usize {
    let cpu_bound = resolve_analysis_worker_count(max_analysis_workers);
    if rss_mb == 0 || memory_soft_limit_mb == 0 {
        return cpu_bound;
    }
    let available_mb = memory_soft_limit_mb.saturating_sub(rss_mb);
    let memory_bound = (available_mb / ANALYSIS_WORKER_MEMORY_RESERVATION_MB).max(1);
    let memory_bound = usize::try_from(memory_bound).unwrap_or(usize::MAX);
    cpu_bound.min(memory_bound).max(1)
}

fn resolve_requested(requested: Option<usize>, capacity: usize) -> usize {
    requested
        .filter(|count| *count > 0)
        .unwrap_or(capacity)
        .min(capacity)
        .max(1)
}

#[derive(Debug, Clone, Copy, thiserror::Error)]
pub enum ResourceError {
    #[error("Evidence {resource:?} allocation {required} exceeds its resource limit {limit}")]
    Limit {
        resource: ResourceKind,
        required: u64,
        limit: u64,
    },
    #[error("Evidence resources are busy")]
    Busy,
    #[error("Evidence resource wait cancelled")]
    Cancelled,
    #[error("Evidence resource wait deadline expired")]
    DeadlineExceeded,
}
impl ResourceError {
    pub fn find<'a>(error: &'a (dyn Error + 'static)) -> Option<&'a Self> {
        use crate::source_runtime::{
            leaf_admission::LeafAdmissionError, leaf_cache::LeafCacheError,
        };
        let mut cause = error;
        loop {
            if let Some(error) = cause.downcast_ref::<Self>() {
                return Some(error);
            }
            if let Some(error) = cause.downcast_ref::<Arc<Self>>() {
                return Some(error.as_ref());
            }
            cause = if let Some(error) = cause.downcast_ref::<std::io::Error>() {
                error.get_ref()?
            } else if let Some(LeafAdmissionError::Resource(error)) =
                cause.downcast_ref::<LeafAdmissionError>()
            {
                error.as_ref()
            } else if let Some(error) = cause.downcast_ref::<LeafCacheError>() {
                match error {
                    LeafCacheError::Resource(error) => error.as_ref(),
                    LeafCacheError::Io(error) => error.as_ref(),
                    error => error.source()?,
                }
            } else {
                cause.source()?
            };
        }
    }

    pub fn into_io(self) -> std::io::Error {
        let kind = match self {
            Self::Busy => std::io::ErrorKind::WouldBlock,
            Self::Cancelled => std::io::ErrorKind::Interrupted,
            Self::DeadlineExceeded => std::io::ErrorKind::TimedOut,
            Self::Limit { .. } => std::io::ErrorKind::OutOfMemory,
        };
        std::io::Error::new(kind, self)
    }
}
impl domain::error::ServiceErrorCategory for ResourceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
            Self::DeadlineExceeded => domain::error::ErrorCategory::Timeout,
            Self::Busy => domain::error::ErrorCategory::Io,
            Self::Limit { .. } => domain::error::ErrorCategory::Validation,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::Busy => Some("RESOURCE_BUSY"),
            Self::Limit { .. } => Some("RESOURCE_LIMIT"),
            _ => None,
        }
    }

    fn safe_details(&self) -> Option<serde_json::Value> {
        match self {
            Self::Limit {
                resource,
                required,
                limit,
            } => Some(serde_json::json!({
                "kind": "resource_limit",
                "resource": resource,
                "required": required.to_string(),
                "limit": limit.to_string(),
            })),
            _ => None,
        }
    }
}

#[derive(Default)]
struct State {
    current: Resources,
    peak: Resources,
    host_charges: host::HostCharges,
}
struct Inner {
    limits: Resources,
    state: Mutex<State>,
    changes: ResourceChange,
    // Serialize the whole ancestor transaction, including snapshots. A successful
    // child grant and every ancestor's retained reservation become visible as one
    // operation; the per-pool state locks alone only protect individual counters.
    transaction: Arc<Mutex<()>>,
    parent: Option<Mutex<ResourcePermit>>,
    reservation_floor: Resources,
    retired: AtomicBool,
    host_headroom: Option<Arc<dyn Fn() -> Option<host::HostObservation> + Send + Sync>>,
    reclaim_requested: AtomicBool,
    deadline_unix_ms: Option<u64>,
}
#[derive(Clone)]
pub struct ResourcePool(Arc<Inner>);
pub struct ResourcePermit {
    pool: ResourcePool,
    request: Resources,
    recent: host::RecentGrant,
}
impl ResourcePool {
    pub fn new(limits: Resources) -> Self {
        Self(Arc::new(Inner {
            limits,
            state: Mutex::new(State::default()),
            changes: ResourceChange::default(),
            transaction: Arc::new(Mutex::new(())),
            parent: None,
            reservation_floor: Resources::default(),
            retired: AtomicBool::new(false),
            host_headroom: None,
            reclaim_requested: AtomicBool::new(false),
            deadline_unix_ms: None,
        }))
    }
    /// Profile/configuration ceiling before transient host pressure. Use this to
    /// build nested owner scopes; instant availability is not a permanent policy.
    pub fn static_limits(&self) -> Resources {
        self.0.limits
    }

    /// Snapshot of the current ledger ceiling, before subtracting live charges.
    /// For new requests use `available`; for permanent validation use `static_limits`.
    pub fn limits(&self) -> Resources {
        if self.0.host_headroom.is_none() {
            return self.static_limits();
        }
        let _transaction = self.0.transaction.lock().unwrap_or_else(|p| p.into_inner());
        self.limits_locked(&mut self.0.state.lock().unwrap_or_else(|p| p.into_inner()))
    }
    pub fn changes(&self) -> ResourceChange {
        self.0.changes.clone()
    }

    fn note_host_pressure(&self, current: Resources, next: Resources, limits: Resources) {
        if self.0.host_headroom.is_some()
            && ((next.bytes > limits.bytes.max(current.bytes) && next.bytes <= self.0.limits.bytes)
                || (next.metadata > limits.metadata.max(current.metadata)
                    && next.metadata <= self.0.limits.metadata))
        {
            self.0.reclaim_requested.store(true, Ordering::Release);
        }
    }

    pub(crate) fn take_reclaim_request(&self) -> bool {
        self.0.reclaim_requested.swap(false, Ordering::AcqRel)
    }

    pub fn available(&self) -> Resources {
        let _transaction = self.0.transaction.lock().unwrap_or_else(|p| p.into_inner());
        self.available_locked()
    }

    fn available_locked(&self) -> Resources {
        let (current, mut available) = {
            let mut state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
            let current = state.current;
            (
                current,
                self.limits_locked(&mut state).saturating_minus(current),
            )
        };
        if let Some(parent) = &self.0.parent {
            let parent = parent.lock().expect("workspace reservation lock poisoned");
            let root = parent.pool.available_locked();
            available = available.minimum(root.plus(parent.request.saturating_minus(current)));
        }
        available
    }
    pub fn snapshot(&self) -> (Resources, Resources) {
        let _transaction = self.0.transaction.lock().unwrap_or_else(|p| p.into_inner());
        let state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        (state.current, state.peak)
    }
    pub fn try_acquire(&self, request: Resources) -> Result<ResourcePermit, ResourceError> {
        self.admit(request, None, false, false)
    }

    /// Acquire the complete budget at a boundary before holding resources needed by this work.
    pub fn acquire_blocking(
        &self,
        request: Resources,
        cancel: &AtomicBool,
    ) -> Result<ResourcePermit, ResourceError> {
        self.admit(request, Some(cancel), true, false)
    }

    /// None is a nonblocking request, used while holding preview/cache locks.
    #[track_caller]
    pub fn acquire(
        &self,
        request: Resources,
        cancel: Option<&AtomicBool>,
    ) -> Result<ResourcePermit, ResourceError> {
        self.admit(request, cancel, false, false)
    }

    /// Reserve a complete allocation unit before dispatch. An empty task owner
    /// may queue; an owner already retaining allocation bytes must not wait for
    /// those same bytes to disappear. In that case Busy is an explicit boundary
    /// failure, so the caller can unwind/reduce the unit instead of self-deadlocking.
    pub fn allocation_unit(
        &self,
        request: Resources,
        cancel: &AtomicBool,
    ) -> Result<ResourcePermit, ResourceError> {
        self.admit(request, Some(cancel), true, true)
    }

    /// For admission boundaries that hold no resources needed by the requested work.
    pub fn wait_for(
        &self,
        request: Resources,
        cancel: &AtomicBool,
    ) -> Result<ResourcePermit, ResourceError> {
        self.acquire_blocking(request, cancel)
    }

    #[track_caller]
    fn admit(
        &self,
        request: Resources,
        cancel: Option<&AtomicBool>,
        wait_child: bool,
        allocation_unit: bool,
    ) -> Result<ResourcePermit, ResourceError> {
        if let Some(pool) = self.routed() {
            return pool.admit(request, cancel, wait_child, allocation_unit);
        }
        if let Some(error) = request.limit_violation(self.0.limits) {
            return Err(error);
        }
        loop {
            let observed = self.0.changes.version();
            let transaction = self.0.transaction.lock().unwrap_or_else(|p| p.into_inner());
            let mut state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
            if !self.active() {
                return Err(ResourceError::Busy);
            }
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                return Err(ResourceError::Cancelled);
            }
            let wait = match self.0.deadline_unix_ms {
                Some(deadline) => {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .expect("resource admission clock precedes the Unix epoch")
                        .as_millis();
                    if now >= u128::from(deadline) {
                        return Err(ResourceError::DeadlineExceeded);
                    }
                    Duration::from_millis((u128::from(deadline) - now).min(10) as u64)
                }
                None => Duration::from_millis(10),
            };
            let next = state.current.plus(request);
            let limits = self.limits_locked(&mut state);
            self.note_host_pressure(state.current, next, limits);
            if next.fits_growth(state.current, limits) && self.grow_parent(next)? {
                let mut recent = host::RecentGrant::default();
                self.apply_usage(&mut state, next, &mut recent);
                return Ok(ResourcePermit {
                    pool: self.clone(),
                    request,
                    recent,
                });
            }
            if cancel.is_none()
                || (self.0.parent.is_some() && !wait_child)
                || (allocation_unit
                    && self.0.parent.is_some()
                    && (state.current != Resources::default()
                        || self.0.reservation_floor != Resources::default()))
            {
                tracing::debug!(
                    request = ?request,
                    current = ?state.current,
                    limits = ?limits,
                    caller = %std::panic::Location::caller(),
                    "Evidence resource admission is busy"
                );
                return Err(ResourceError::Busy);
            }
            drop(state);
            drop(transaction);
            self.0.changes.wait_for_change(observed, wait);
        }
    }
}
impl ResourcePermit {
    /// Transfer a parsing reservation to retained metadata without acquiring
    /// additional capacity while holding the larger parsing reservation.
    pub fn shrink(mut self, request: Resources) -> Result<Self, ResourceError> {
        if let Some(error) = request.limit_violation(self.request) {
            return Err(error);
        }
        {
            let _transaction = self
                .pool
                .0
                .transaction
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            let mut state = self.pool.0.state.lock().unwrap_or_else(|p| p.into_inner());
            let next = state.current.minus(self.request).plus(request);
            self.pool.apply_usage(&mut state, next, &mut self.recent);
            self.pool.update_parent(&state);
        }
        self.request = request;
        self.pool.0.changes.notify();
        Ok(self)
    }
}
impl Drop for ResourcePermit {
    fn drop(&mut self) {
        {
            let _transaction = self
                .pool
                .0
                .transaction
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            let mut state = self.pool.0.state.lock().unwrap_or_else(|p| p.into_inner());
            let next = state.current.minus(self.request);
            self.pool.apply_usage(&mut state, next, &mut self.recent);
            self.pool.update_parent(&state);
        }
        self.pool.0.changes.notify();
    }
}

pub struct Workspace(ResourcePool);
impl Workspace {
    pub fn pool(&self) -> ResourcePool {
        self.0.clone()
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        {
            let _transaction = self
                .0
                 .0
                .transaction
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            let state = self.0 .0.state.lock().unwrap_or_else(|p| p.into_inner());
            self.0 .0.retired.store(true, Ordering::Release);
            self.0.update_parent(&state);
        }
        self.0 .0.changes.notify();
    }
}
pub fn pool_for(lease: Option<&crate::source_runtime::SourcePublicationLease>) -> ResourcePool {
    lease
        .map(|l| l.resource_pool())
        .unwrap_or_else(current_pool)
}

pub fn global_pool() -> &'static ResourcePool {
    static POOL: LazyLock<ResourcePool> = LazyLock::new(|| {
        let policy = process_resource_policy();
        let mut pool = ResourcePool::new(Resources {
            bytes: policy.root_bytes,
            metadata: policy.metadata_limit_bytes(),
            readers: u64::MAX,
            handles: u64::MAX,
            workers: u64::MAX,
            catalogs: u64::MAX,
            cpu: default_cpu_budget() as u64,
            io_domains: u64::MAX,
        });
        let inner = Arc::get_mut(&mut pool.0).expect("resource pool is exclusively initialized");
        inner.host_headroom = Some(Arc::new(move || {
            host_memory_snapshot().observation(policy, std::time::Instant::now())
        }));
        pool
    });
    &POOL
}

#[cfg(test)]
#[path = "../tests/unit/resource_budget.rs"]
mod tests;
