//! Allocation ownership shared by import factories and preview E01 plans.
use crate::resource_budget::{
    global_pool, ResourceError, ResourceKind, ResourcePool, Resources, MIB,
};
use evidence_core::reader::{ReaderAdmission, ReaderAllocationScope, ReaderResourceHold};
use evidence_core::{EvidenceReader, ReaderInfo};
use std::{
    io,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

pub struct SharedPlan {
    pub plan: image_e01::E01OpenPlan,
}

#[derive(Clone, Default)]
pub struct ResourceRoute(Arc<Mutex<RouteState>>);

#[derive(Default)]
struct RouteState {
    reader_scope: Option<Arc<dyn ReaderAllocationScope>>,
    allocation_pool: Option<ResourcePool>,
    collection_root: Option<ResourcePool>,
}
impl ResourceRoute {
    /// Capture an explicit allocation owner for parsing and all future reader
    /// opens, including opens on other threads without a routing TLS scope.
    pub fn for_pool(pool: ResourcePool) -> Self {
        Self(Arc::new(Mutex::new(RouteState {
            reader_scope: Some(Arc::new(WorkspaceAdmission(pool.clone()))),
            allocation_pool: Some(pool),
            collection_root: None,
        })))
    }
    /// Keep plan metadata charged to its producer. Readers of a frozen
    /// collection may be opened by another activity in the same budget tree.
    pub fn for_collection(pool: ResourcePool) -> Self {
        Self(Arc::new(Mutex::new(RouteState {
            collection_root: Some(pool.root_pool()),
            allocation_pool: Some(pool),
            reader_scope: None,
        })))
    }
    fn for_reader_scope(scope: Option<Arc<dyn ReaderAllocationScope>>) -> Self {
        Self(Arc::new(Mutex::new(RouteState {
            reader_scope: scope,
            ..Default::default()
        })))
    }
    pub fn allocation_pool(&self) -> Option<ResourcePool> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .allocation_pool
            .clone()
    }
    pub fn bind(&self, scope: Arc<dyn ReaderAllocationScope>) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .reader_scope = Some(scope);
    }
    pub fn scope(&self) -> Option<Arc<dyn ReaderAllocationScope>> {
        let state = self.0.lock().unwrap_or_else(|p| p.into_inner());
        state.reader_scope.clone().or_else(|| {
            let root = state.collection_root.as_ref()?;
            // Without a matching consumer, retain the original ownership;
            // a retired producer rejects the open rather than using the root.
            let pool = root
                .scoped_consumer()
                .or_else(|| state.allocation_pool.clone())?;
            Some(Arc::new(WorkspaceAdmission(pool)) as Arc<dyn ReaderAllocationScope>)
        })
    }
}
pub struct WorkspaceAdmission(pub crate::resource_budget::ResourcePool);
impl WorkspaceAdmission {
    fn acquire_resources(&self, resources: Resources) -> io::Result<Arc<dyn ReaderResourceHold>> {
        if !self.active() {
            return Err(ResourceError::Cancelled.into_io());
        }
        self.0
            .try_acquire(resources, None)
            .map(|permit| Arc::new(permit) as Arc<dyn ReaderResourceHold>)
            .map_err(|error| {
                if matches!(error, ResourceError::Busy) && !self.active() {
                    ResourceError::Cancelled.into_io()
                } else {
                    error.into_io()
                }
            })
    }
}
impl ReaderAllocationScope for WorkspaceAdmission {
    fn active(&self) -> bool {
        self.0.active()
    }
    fn available_work_bytes(&self) -> u64 {
        self.0.available().bytes
    }
    fn require_reader_capacity(&self, readers: u64, handles: u64) -> io::Result<()> {
        if !self.active() {
            return Err(ResourceError::Cancelled.into_io());
        }
        match (Resources {
            readers,
            handles,
            ..Default::default()
        })
        .limit_violation(self.0.limits())
        {
            Some(error) => Err(error.into_io()),
            None => Ok(()),
        }
    }
    fn acquire(&self, bytes: u64, handles: u64) -> io::Result<Arc<dyn ReaderResourceHold>> {
        self.acquire_resources(Resources {
            bytes,
            readers: 1,
            handles,
            ..Default::default()
        })
    }
    fn acquire_window(&self, bytes: u64, handles: u64) -> io::Result<Arc<dyn ReaderResourceHold>> {
        self.acquire_resources(Resources {
            bytes,
            handles,
            ..Default::default()
        })
    }
    fn acquire_work(&self, bytes: u64, workers: u64) -> io::Result<Arc<dyn ReaderResourceHold>> {
        self.acquire_resources(Resources {
            bytes,
            workers,
            ..Default::default()
        })
    }
}
#[derive(Clone)]
pub struct ReaderBudget {
    pub bytes: u64,
    pub handles: u64,
    pub route: ResourceRoute,
}
impl ReaderBudget {
    pub fn for_reader(
        bytes: u64,
        handles: u64,
        scope: Option<Arc<dyn ReaderAllocationScope>>,
    ) -> Self {
        Self {
            bytes,
            handles,
            route: ResourceRoute::for_reader_scope(scope),
        }
    }
}
impl ReaderAdmission for ReaderBudget {
    fn reserve_work(&self, bytes: u64) -> io::Result<Option<Arc<dyn ReaderResourceHold>>> {
        if let Some(scope) = self.route.scope() {
            if !scope.active() {
                return Err(ResourceError::Cancelled.into_io());
            }
            return scope.acquire_work(bytes, 0).map(Some);
        }
        global_pool()
            .try_acquire(
                Resources {
                    bytes,
                    ..Default::default()
                },
                None,
            )
            .map(|permit| Some(Arc::new(permit) as Arc<dyn ReaderResourceHold>))
            .map_err(ResourceError::into_io)
    }
    fn acquire(&self) -> io::Result<Arc<dyn ReaderResourceHold>> {
        if self.bytes > 192 * MIB {
            return Err(ResourceError::Limit {
                resource: ResourceKind::Bytes,
                required: self.bytes,
                limit: 192 * MIB,
            }
            .into_io());
        }
        if let Some(scope) = self.route.scope() {
            if !scope.active() {
                return Err(ResourceError::Cancelled.into_io());
            }
            return scope.acquire(self.bytes, self.handles);
        }
        // Preview has no import cancellation token; its cache supplies a
        // case-scoped cancellation token through CaseReaderAdmission instead.
        global_pool()
            .try_acquire(
                Resources {
                    bytes: self.bytes,
                    readers: 1,
                    handles: self.handles,
                    ..Default::default()
                },
                None,
            )
            .map(|p| Arc::new(p) as Arc<dyn ReaderResourceHold>)
            .map_err(ResourceError::into_io)
    }
}
pub struct CaseReaderAdmission {
    pub budget: ReaderBudget,
    pub cancel: Arc<AtomicBool>,
}
impl ReaderAdmission for CaseReaderAdmission {
    fn reserve_work(&self, bytes: u64) -> io::Result<Option<Arc<dyn ReaderResourceHold>>> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(ResourceError::Cancelled.into_io());
        }
        self.budget.reserve_work(bytes)
    }
    fn acquire(&self) -> io::Result<Arc<dyn ReaderResourceHold>> {
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(ResourceError::Cancelled.into_io());
            }
            let changes = global_pool().changes();
            let observed = changes.version();
            match self.budget.acquire() {
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        && self.budget.route.scope().is_none() =>
                {
                    changes.wait_for_change(observed, std::time::Duration::from_millis(10));
                }
                result => return result,
            }
        }
    }
}
pub fn open_e01_plan(
    path: &Path,
    cancel: Option<&AtomicBool>,
    case_cancel: Option<Arc<AtomicBool>>,
    route: ResourceRoute,
) -> io::Result<image_e01::E01OpenPlan> {
    let segment_paths = image_e01::existing_segment_paths(path, 512)?;
    let pool = route
        .allocation_pool()
        .unwrap_or_else(|| global_pool().clone());
    let (plan, parse) = image_e01::E01Reader::open_admitted_plan(
        path,
        segment_paths.len() as u32,
        cancel,
        |charge| {
            let request = Resources {
                bytes: charge.bytes,
                metadata: charge.metadata,
                handles: charge.handles,
                ..Default::default()
            };
            // Never wait for phase growth while holding the inventory permit.
            // Busy unwinds the open, letting the owning scheduler retry later.
            if cancel.is_some_and(|token| token.load(std::sync::atomic::Ordering::Acquire)) {
                return Err(ResourceError::Cancelled.into_io());
            }
            pool.try_acquire(request, None)
                .map_err(ResourceError::into_io)
        },
    )?;
    let bytes = plan.metadata_bytes();
    let budget = ReaderBudget {
        bytes: plan.reader_memory_bound(),
        handles: plan.segment_count() as u64,
        route,
    };
    if budget.bytes > 192 * MIB {
        return Err(ResourceError::Limit {
            resource: ResourceKind::Bytes,
            required: budget.bytes,
            limit: 192 * MIB,
        }
        .into_io());
    }
    let metadata = parse
        .shrink(Resources {
            bytes,
            metadata: bytes,
            ..Default::default()
        })
        .map_err(ResourceError::into_io)?;
    let admission: Arc<dyn ReaderAdmission> = match case_cancel {
        Some(cancel) => Arc::new(CaseReaderAdmission { budget, cancel }),
        None => Arc::new(budget),
    };
    Ok(plan.with_resources(Arc::new(metadata), admission))
}

pub struct BudgetedReader {
    pub reader: Box<dyn EvidenceReader>,
    pub _hold: Arc<dyn ReaderResourceHold>,
    pub _metadata: Arc<dyn ReaderResourceHold>,
    pub budget: ReaderBudget,
}
impl std::io::Read for BudgetedReader {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.reader.read(b)
    }
}
impl std::io::Seek for BudgetedReader {
    fn seek(&mut self, p: std::io::SeekFrom) -> io::Result<u64> {
        self.reader.seek(p)
    }
}
impl EvidenceReader for BudgetedReader {
    fn reserve_work(&self, bytes: u64) -> io::Result<Option<Arc<dyn ReaderResourceHold>>> {
        self.budget.reserve_work(bytes)
    }
    fn info(&self) -> &ReaderInfo {
        self.reader.info()
    }
    fn preferred_read_granularity(&self) -> usize {
        self.reader.preferred_read_granularity()
    }
    fn read_metrics(&self) -> evidence_core::reader::EvidenceReadMetrics {
        self.reader.read_metrics()
    }
}
