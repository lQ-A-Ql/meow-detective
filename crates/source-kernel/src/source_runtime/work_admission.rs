use std::{
    io,
    sync::{atomic::AtomicBool, Arc, LazyLock, Mutex},
    time::Duration,
};

use super::range_view::check_active;
use crate::resource_budget::{
    ResourceChange, ResourceError, ResourcePermit, ResourcePool, Resources,
};
use domain::structure::ReadPriority;

#[derive(Clone)]
pub struct WorkAdmission(Arc<Admission>);
struct Admission {
    pool: ResourcePool,
    waiting: Mutex<[u64; 3]>,
    changes: ResourceChange,
}
pub struct WorkPermit {
    permit: Option<ResourcePermit>,
    admission: WorkAdmission,
}
struct Waiting {
    admission: WorkAdmission,
    rank: usize,
}

impl WorkAdmission {
    pub fn new(pool: ResourcePool) -> Self {
        Self(Arc::new(Admission {
            changes: pool.changes(),
            pool,
            waiting: Mutex::new([0; 3]),
        }))
    }

    /// Call after setting a cancellation flag for prompt wakeup of registered waiters.
    pub fn notify_cancelled(&self) {
        self.0.changes.notify();
    }

    pub fn pending(&self) -> io::Result<[u64; 3]> {
        self.0
            .waiting
            .lock()
            .map(|waiting| *waiting)
            .map_err(|_| io::Error::other("work admission lock poisoned"))
    }

    pub fn acquire(
        &self,
        priority: ReadPriority,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<WorkPermit> {
        check_active(cancel, deadline)?;
        let rank = priority as usize;
        self.0
            .waiting
            .lock()
            .map_err(|_| io::Error::other("work admission lock poisoned"))?[rank] += 1;
        let _waiting = Waiting {
            admission: self.clone(),
            rank,
        };
        loop {
            let observed = self.0.changes.version();
            check_active(cancel, deadline)?;
            let waiting = self
                .0
                .waiting
                .lock()
                .map_err(|_| io::Error::other("work admission lock poisoned"))?;
            if !waiting[..rank].iter().any(|count| *count > 0) {
                match self.0.pool.try_acquire(
                    Resources {
                        cpu: 1,
                        ..Default::default()
                    },
                    None,
                ) {
                    Ok(permit) => {
                        return Ok(WorkPermit {
                            permit: Some(permit),
                            admission: self.clone(),
                        })
                    }
                    Err(ResourceError::Busy) => {}
                    Err(error) => return Err(error.into_io()),
                }
            }
            drop(waiting);
            // Legacy AtomicBool callers retain the existing bounded cancellation recheck.
            self.0
                .changes
                .wait_for_change(observed, Duration::from_millis(10));
        }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut waiting = self
            .admission
            .0
            .waiting
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        waiting[self.rank] -= 1;
        drop(waiting);
        self.admission.0.changes.notify();
    }
}
impl Drop for WorkPermit {
    fn drop(&mut self) {
        drop(self.permit.take());
        self.admission.0.changes.notify();
    }
}

pub fn global_admission() -> &'static WorkAdmission {
    static ADMISSION: LazyLock<WorkAdmission> =
        LazyLock::new(|| WorkAdmission::new(crate::resource_budget::global_pool().clone()));
    &ADMISSION
}
