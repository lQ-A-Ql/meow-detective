//! Process-wide admission for estimated resident allocations and finite resources.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

pub const MIB: u64 = 1024 * 1024;
pub const WORKSPACE_BYTES: u64 = 1020 * MIB;
pub const ENUMERATION_BYTES: u64 = 560 * MIB;
mod host;
pub use host::{available_memory_bytes, process_memory_capacity_bytes};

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Resources {
    pub bytes: u64,
    pub readers: u64,
    pub handles: u64,
    pub workers: u64,
    pub cpu: u64,
    pub metadata: u64,
    pub catalogs: u64,
}
impl Resources {
    fn fits(self, limit: Self) -> bool {
        self.bytes <= limit.bytes
            && self.readers <= limit.readers
            && self.handles <= limit.handles
            && self.workers <= limit.workers
            && self.cpu <= limit.cpu
            && self.metadata <= limit.metadata
            && self.catalogs <= limit.catalogs
    }
    fn plus(self, rhs: Self) -> Self {
        Self {
            bytes: self.bytes.saturating_add(rhs.bytes),
            readers: self.readers.saturating_add(rhs.readers),
            handles: self.handles.saturating_add(rhs.handles),
            workers: self.workers.saturating_add(rhs.workers),
            cpu: self.cpu.saturating_add(rhs.cpu),
            metadata: self.metadata.saturating_add(rhs.metadata),
            catalogs: self.catalogs.saturating_add(rhs.catalogs),
        }
    }
    fn minus(self, rhs: Self) -> Self {
        Self {
            bytes: self.bytes - rhs.bytes,
            readers: self.readers - rhs.readers,
            handles: self.handles - rhs.handles,
            workers: self.workers - rhs.workers,
            cpu: self.cpu - rhs.cpu,
            metadata: self.metadata - rhs.metadata,
            catalogs: self.catalogs - rhs.catalogs,
        }
    }
    fn maximum(self, rhs: Self) -> Self {
        Self {
            bytes: self.bytes.max(rhs.bytes),
            readers: self.readers.max(rhs.readers),
            handles: self.handles.max(rhs.handles),
            workers: self.workers.max(rhs.workers),
            cpu: self.cpu.max(rhs.cpu),
            metadata: self.metadata.max(rhs.metadata),
            catalogs: self.catalogs.max(rhs.catalogs),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ResourceError {
    #[error("Evidence allocation exceeds the process resource budget")]
    Limit,
    #[error("Evidence resources are busy")]
    Busy,
    #[error("Evidence resource wait cancelled")]
    Cancelled,
}
impl ResourceError {
    pub fn into_io(self) -> std::io::Error {
        let kind = match self {
            Self::Busy => std::io::ErrorKind::WouldBlock,
            Self::Cancelled => std::io::ErrorKind::Interrupted,
            Self::Limit => std::io::ErrorKind::OutOfMemory,
        };
        std::io::Error::new(kind, self)
    }
}
impl transport::ServiceErrorCategory for ResourceError {
    fn category(&self) -> transport::ErrorCategory {
        match self {
            Self::Cancelled => transport::ErrorCategory::Cancelled,
            Self::Busy => transport::ErrorCategory::Io,
            Self::Limit => transport::ErrorCategory::Validation,
        }
    }
}

#[derive(Default)]
struct State {
    current: Resources,
    peak: Resources,
}
struct Inner {
    limits: Resources,
    state: Mutex<State>,
    changed: Condvar,
    parent: Option<Mutex<ResourcePermit>>,
    retired: AtomicBool,
    host_memory: bool,
}
#[derive(Clone)]
pub struct ResourcePool(Arc<Inner>);
pub struct ResourcePermit {
    pool: ResourcePool,
    request: Resources,
}
impl ResourcePool {
    pub fn new(limits: Resources) -> Self {
        Self(Arc::new(Inner {
            limits,
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            parent: None,
            retired: AtomicBool::new(false),
            host_memory: false,
        }))
    }
    pub fn limits(&self) -> Resources {
        let mut limits = self.0.limits;
        if self.0.host_memory {
            limits.bytes = process_memory_capacity_bytes();
            limits.metadata = limits.bytes;
        }
        limits
    }
    pub fn available(&self) -> Resources {
        let limits = self.limits();
        let current = self.snapshot().0;
        let mut available = Resources {
            bytes: limits.bytes.saturating_sub(current.bytes),
            metadata: limits.metadata.saturating_sub(current.metadata),
            readers: limits.readers.saturating_sub(current.readers),
            handles: limits.handles.saturating_sub(current.handles),
            workers: limits.workers.saturating_sub(current.workers),
            cpu: limits.cpu.saturating_sub(current.cpu),
            catalogs: limits.catalogs.saturating_sub(current.catalogs),
        };
        if let Some(parent) = &self.0.parent {
            let parent = parent.lock().expect("workspace reservation lock poisoned");
            let root = parent.pool.available();
            available.bytes = available.bytes.min(
                root.bytes
                    .saturating_add(parent.request.bytes.saturating_sub(current.bytes)),
            );
        }
        available
    }
    pub fn snapshot(&self) -> (Resources, Resources) {
        let state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        (state.current, state.peak)
    }
    /// None is a nonblocking request, used while holding preview/cache locks.
    #[track_caller]
    pub fn acquire(
        &self,
        request: Resources,
        cancel: Option<&AtomicBool>,
    ) -> Result<ResourcePermit, ResourceError> {
        if !request.fits(self.0.limits) {
            return Err(ResourceError::Limit);
        }
        let mut state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            if self.0.retired.load(Ordering::Acquire) {
                return Err(ResourceError::Busy);
            }
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                return Err(ResourceError::Cancelled);
            }
            let next = state.current.plus(request);
            if next.fits(self.limits()) && self.grow_parent(next)? {
                state.current = next;
                state.peak = state.peak.maximum(next);
                return Ok(ResourcePermit {
                    pool: self.clone(),
                    request,
                });
            }
            if cancel.is_none() || self.0.parent.is_some() {
                tracing::debug!(
                    request = ?request,
                    current = ?state.current,
                    limits = ?self.0.limits,
                    caller = %std::panic::Location::caller(),
                    "Evidence resource admission is busy"
                );
                return Err(ResourceError::Busy);
            }
            state = self
                .0
                .changed
                .wait_timeout(state, Duration::from_millis(50))
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }
}
impl ResourcePermit {
    /// Transfer a parsing reservation to retained metadata without acquiring
    /// additional capacity while holding the larger parsing reservation.
    pub fn shrink(mut self, request: Resources) -> Result<Self, ResourceError> {
        if !request.fits(self.request) {
            return Err(ResourceError::Limit);
        }
        {
            let mut state = self.pool.0.state.lock().unwrap_or_else(|p| p.into_inner());
            state.current = state.current.minus(self.request).plus(request);
            self.pool.update_parent(&state);
        }
        self.request = request;
        self.pool.0.changed.notify_all();
        Ok(self)
    }
}
impl Drop for ResourcePermit {
    fn drop(&mut self) {
        let mut state = self.pool.0.state.lock().unwrap_or_else(|p| p.into_inner());
        state.current = state.current.minus(self.request);
        self.pool.update_parent(&state);
        self.pool.0.changed.notify_all();
    }
}

impl ResourcePool {
    /// Admit the complete import before allocating any phase working sets.
    pub fn workspace(&self, cancel: &AtomicBool) -> Result<Workspace, ResourceError> {
        let parent = self.acquire(
            Resources {
                bytes: WORKSPACE_BYTES,
                ..Default::default()
            },
            Some(cancel),
        )?;
        let pool = Self(Arc::new(Inner {
            limits: self.limits(),
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            parent: Some(Mutex::new(parent)),
            retired: AtomicBool::new(false),
            host_memory: false,
        }));
        Ok(Workspace(pool))
    }
    pub fn active(&self) -> bool {
        !self.0.retired.load(Ordering::Acquire)
    }
    fn grow_parent(&self, next: Resources) -> Result<bool, ResourceError> {
        let Some(parent) = &self.0.parent else {
            return Ok(true);
        };
        let mut parent = parent.lock().expect("workspace reservation lock poisoned");
        let request = parent.request.maximum(next);
        if request == parent.request {
            return Ok(true);
        }
        let mut state = parent
            .pool
            .0
            .state
            .lock()
            .expect("resource pool lock poisoned");
        let total = state.current.minus(parent.request).plus(request);
        if !total.fits(parent.pool.limits()) {
            return Ok(false);
        }
        state.current = total;
        state.peak = state.peak.maximum(total);
        drop(state);
        parent.request = request;
        Ok(true)
    }
    fn update_parent(&self, state: &State) {
        if !self.active() {
            if let Some(parent) = &self.0.parent {
                let mut parent = parent.lock().unwrap_or_else(|p| p.into_inner());
                let remaining = state.current;
                let mut root = parent
                    .pool
                    .0
                    .state
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                root.current = root.current.minus(parent.request).plus(remaining);
                drop(root);
                parent.request = remaining;
                parent.pool.0.changed.notify_all();
            }
        }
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
        let state = self.0 .0.state.lock().unwrap_or_else(|p| p.into_inner());
        self.0 .0.retired.store(true, Ordering::Release);
        self.0.update_parent(&state);
        self.0 .0.changed.notify_all();
    }
}
pub fn pool_for(lease: Option<&crate::source_runtime::SourcePublicationLease>) -> ResourcePool {
    lease
        .map(|l| l.resource_pool())
        .unwrap_or_else(|| global_pool().clone())
}

pub fn global_pool() -> &'static ResourcePool {
    static POOL: LazyLock<ResourcePool> = LazyLock::new(|| {
        let mut pool = ResourcePool::new(Resources {
            bytes: u64::MAX,
            metadata: u64::MAX,
            readers: u64::MAX,
            handles: u64::MAX,
            workers: u64::MAX,
            catalogs: u64::MAX,
            cpu: default_cpu_budget() as u64,
        });
        Arc::get_mut(&mut pool.0)
            .expect("resource pool is exclusively initialized")
            .host_memory = true;
        pool
    });
    &POOL
}

#[cfg(test)]
#[path = "../tests/unit/resource_budget.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/unit/elastic_resource_budget.rs"]
mod elastic_tests;
