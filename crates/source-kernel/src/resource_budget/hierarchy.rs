use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use super::{Inner, ResourceError, ResourcePool, Resources, State, Workspace, WORKSPACE_BYTES};

impl ResourcePool {
    pub fn bounded_scope(
        &self,
        limits: Resources,
        deadline_unix_ms: Option<u64>,
    ) -> Result<Workspace, ResourceError> {
        if let Some(pool) = self.routed() {
            return pool.bounded_scope(limits, deadline_unix_ms);
        }
        let parent = self.acquire(Resources::default(), None)?;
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
        let parent = self.acquire(reservation_floor, None)?;
        Ok(self.child(
            self.0.limits,
            reservation_floor,
            parent,
            self.0.deadline_unix_ms,
        ))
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
        let parent = self.wait_for(reservation_floor, cancel)?;
        Ok(self.child(
            self.0.limits,
            reservation_floor,
            parent,
            self.0.deadline_unix_ms,
        ))
    }

    /// Admit the complete import before allocating any phase working sets.
    pub fn workspace(&self, cancel: &AtomicBool) -> Result<Workspace, ResourceError> {
        if let Some(pool) = self.routed() {
            return pool.workspace(cancel);
        }
        let reservation_floor = Resources {
            bytes: WORKSPACE_BYTES,
            ..Default::default()
        };
        let parent = if self.0.reservation_floor == Resources::default() {
            self.wait_for(reservation_floor, cancel)?
        } else {
            if let Some(error) = self
                .snapshot()
                .0
                .plus(reservation_floor)
                .limit_violation(self.0.limits)
            {
                return Err(error);
            }
            self.acquire(reservation_floor, Some(cancel))?
        };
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
            state: Mutex::new(State::default()),
            changes: self.0.changes.clone(),
            transaction: self.0.transaction.clone(),
            parent: Some(Mutex::new(parent)),
            reservation_floor,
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

    pub(super) fn grow_parent(&self, next: Resources) -> Result<bool, ResourceError> {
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
        let active = parent.pool.active();
        let limits = parent.pool.limits();
        let fits = total.fits_growth(state.current, limits);
        if !active || !fits {
            parent.pool.note_host_pressure(state.current, total, limits);
            tracing::debug!(
                parent_is_root = parent.pool.0.parent.is_none(),
                parent_host_memory = parent.pool.0.host_headroom.is_some(),
                parent_active = active,
                parent_fits = fits,
                next = ?next,
                current = ?state.current,
                proposed = ?total,
                limits = ?limits,
                request = ?request,
                "Evidence parent resource admission is busy"
            );
            return Ok(false);
        }
        if !parent.pool.grow_parent(total)? {
            return Ok(false);
        }
        state.current = total;
        state.peak = state.peak.maximum(total);
        drop(state);
        parent.request = request;
        Ok(true)
    }

    pub(super) fn update_parent(&self, state: &State) {
        if let Some(parent) = &self.0.parent {
            let mut parent = parent.lock().expect("workspace reservation lock poisoned");
            let remaining = if self.0.retired.load(Ordering::Acquire) {
                state.current
            } else {
                state.current.maximum(self.0.reservation_floor)
            };
            let mut root = parent
                .pool
                .0
                .state
                .lock()
                .expect("resource pool lock poisoned");
            root.current = root.current.minus(parent.request).plus(remaining);
            parent.pool.update_parent(&root);
            drop(root);
            parent.request = remaining;
        }
    }
}
