use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use super::{Inner, ResourceError, ResourcePool, Resources, State, Workspace};

impl ResourcePool {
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
        if let Some(pool) = self.routed() {
            return pool.workspace_for(reservation_floor, cancel);
        }
        if let Some(error) = self
            .snapshot()
            .0
            .plus(reservation_floor)
            .limit_violation(self.0.limits)
        {
            return Err(error);
        }
        let parent = self.acquire_blocking(reservation_floor, cancel)?;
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
            parent.pool.log_admission_busy(
                request,
                state.current,
                total,
                limits,
                host_diag,
                active,
                caller,
            );
            return Ok(false);
        }
        if !parent.pool.grow_parent(total, caller)? {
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
