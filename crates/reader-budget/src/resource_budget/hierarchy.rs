use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use super::{
    HostMemorySnapshot, Inner, ProcessResourcePolicy, ResourceError, ResourcePermit, ResourcePool,
    Resources, State, Workspace, DEFAULT_BLOCKING_ADMISSION_TIMEOUT,
};

impl ResourcePool {
    /// Construct a root pool backed by a caller-supplied host memory sampler.
    pub fn with_host_headroom(
        limits: Resources,
        policy: ProcessResourcePolicy,
        sampler: Arc<dyn Fn() -> HostMemorySnapshot + Send + Sync>,
    ) -> Self {
        let mut pool = Self::new(limits);
        let inner = Arc::get_mut(&mut pool.0).expect("resource pool is exclusively initialized");
        inner.host_headroom = Some(Arc::new(move || {
            sampler().observation(policy, Instant::now())
        }));
        pool
    }

    #[track_caller]
    pub fn acquire_blocking_timeout(
        &self,
        request: Resources,
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> Result<ResourcePermit, ResourceError> {
        self.admit(
            request,
            Some(cancel),
            Some(timeout),
            std::panic::Location::caller(),
        )
    }

    pub(super) fn blocking_wait(
        &self,
        blocking_deadline: Option<Instant>,
        blocking_timeout: Option<Duration>,
        request: Resources,
        caller: &'static std::panic::Location<'static>,
    ) -> Result<Duration, ResourceError> {
        let mut wait = match self.0.deadline_unix_ms {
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
        if let Some(deadline) = blocking_deadline {
            let now = Instant::now();
            if now >= deadline {
                tracing::warn!(
                    waited_ms = blocking_timeout.unwrap_or_default().as_millis() as u64,
                    requested_bytes = request.bytes,
                    caller = %caller,
                    "Blocking evidence resource admission timed out"
                );
                return Err(ResourceError::DeadlineExceeded);
            }
            wait = wait.min(deadline - now);
        }
        Ok(wait)
    }
    pub fn bounded_scope(
        &self,
        limits: Resources,
        deadline_unix_ms: Option<u64>,
    ) -> Result<Workspace, ResourceError> {
        if let Some(pool) = self.routed() {
            return pool.bounded_scope(limits, deadline_unix_ms);
        }
        let parent = self.try_acquire(Resources::default(), None)?;
        Ok(self.child(
            limits.minimum(self.0.limits),
            Resources::default(),
            parent,
            deadline_unix_ms,
        ))
    }

    pub fn try_workspace(
        &self,
        reservation_floor: Resources,
        cancel: &AtomicBool,
    ) -> Result<Workspace, ResourceError> {
        if let Some(pool) = self.routed() {
            return pool.try_workspace(reservation_floor, cancel);
        }
        if cancel.load(Ordering::Acquire) {
            return Err(ResourceError::Cancelled);
        }
        let parent = self.try_acquire(reservation_floor, Some(cancel))?;
        Ok(self.child(
            self.0.limits,
            reservation_floor,
            parent,
            self.0.deadline_unix_ms,
        ))
    }

    /// Nonblocking preparation admission with an explicit hard limit for its
    /// already-live payload plus its required preparation working set.
    pub fn try_workspace_alongside_live(
        &self,
        reservation_floor: Resources,
        cancel: &AtomicBool,
    ) -> Result<Workspace, ResourceError> {
        if let Some(pool) = self.routed() {
            return pool.try_workspace_alongside_live(reservation_floor, cancel);
        }
        if cancel.load(Ordering::Acquire) {
            return Err(ResourceError::Cancelled);
        }
        if let Some(error) = self
            .snapshot()
            .0
            .plus(reservation_floor)
            .limit_violation(self.static_limits())
        {
            return Err(error);
        }
        self.try_workspace(reservation_floor, cancel)
    }

    /// Admit preparation before it allocates work, retaining existing allocations in this scope.
    pub fn workspace_for(
        &self,
        reservation_floor: Resources,
        cancel: &AtomicBool,
    ) -> Result<Workspace, ResourceError> {
        self.workspace_for_timeout(
            reservation_floor,
            cancel,
            DEFAULT_BLOCKING_ADMISSION_TIMEOUT,
        )
    }

    /// Admit preparation with an explicit wait limit.
    pub fn workspace_for_timeout(
        &self,
        reservation_floor: Resources,
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> Result<Workspace, ResourceError> {
        if let Some(pool) = self.routed() {
            return pool.workspace_for_timeout(reservation_floor, cancel, timeout);
        }
        if let Some(error) = self
            .snapshot()
            .0
            .plus(reservation_floor)
            .limit_violation(self.0.limits)
        {
            return Err(error);
        }
        let parent = self.acquire_blocking_timeout(reservation_floor, cancel, timeout)?;
        Ok(self.child(
            self.0.limits,
            reservation_floor,
            parent,
            self.0.deadline_unix_ms,
        ))
    }

    fn child(
        &self,
        limits: Resources,
        reservation_floor: Resources,
        parent: super::ResourcePermit,
        deadline_unix_ms: Option<u64>,
    ) -> Workspace {
        Workspace(Self(Arc::new(Inner {
            limits,
            state: Mutex::new(State {
                reservation_floor,
                ..State::default()
            }),
            changes: self.0.changes.clone(),
            transaction: self.0.transaction.clone(),
            parent: Some(Mutex::new(parent)),
            retired: AtomicBool::new(false),
            host_headroom: None,
            reclaim_requested: AtomicBool::new(false),
            deadline_unix_ms: self
                .0
                .deadline_unix_ms
                .into_iter()
                .chain(deadline_unix_ms)
                .min(),
        })))
    }

    pub fn active(&self) -> bool {
        !self.0.retired.load(Ordering::Acquire)
            && self.0.parent.as_ref().is_none_or(|parent| {
                parent
                    .lock()
                    .expect("resource parent lock poisoned")
                    .pool
                    .active()
            })
    }

    pub(super) fn grow_parent(
        &self,
        next: Resources,
        caller: &'static std::panic::Location<'static>,
        log_busy: bool,
    ) -> Result<bool, ResourceError> {
        let Some(parent) = &self.0.parent else {
            return Ok(true);
        };
        let mut parent = parent.lock().expect("workspace reservation lock poisoned");
        let parent = &mut *parent;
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
        let active = parent.pool.active();
        let (limits, host_diag) = parent.pool.limits_with_diag_locked(&mut state);
        let fits = total.fits_growth(state.current, limits);
        if !active || !fits {
            parent.pool.note_host_pressure(state.current, total, limits);
            if log_busy {
                parent.pool.log_admission_busy(
                    request,
                    state.current,
                    total,
                    limits,
                    host_diag,
                    active,
                    caller,
                );
            }
            return Ok(false);
        }
        if !parent.pool.grow_parent(total, caller, log_busy)? {
            return Ok(false);
        }
        parent
            .pool
            .apply_usage(&mut state, total, &mut parent.recent);
        drop(state);
        parent.request = request;
        Ok(true)
    }

    pub(super) fn update_parent(&self, state: &State) {
        if let Some(parent) = &self.0.parent {
            let mut parent = parent.lock().expect("workspace reservation lock poisoned");
            let parent = &mut *parent;
            let remaining = if self.0.retired.load(Ordering::Acquire) {
                state.current
            } else {
                state.current.maximum(state.reservation_floor)
            };
            let mut root = parent
                .pool
                .0
                .state
                .lock()
                .expect("resource pool lock poisoned");
            let total = root.current.minus(parent.request).plus(remaining);
            parent
                .pool
                .apply_usage(&mut root, total, &mut parent.recent);
            parent.pool.update_parent(&root);
            drop(root);
            parent.request = remaining;
        }
    }
}
