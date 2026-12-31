//! Synchronous callers drive leaf scheduling and nonblocking resource admission.
//! Permits authorize scheduling only; evidence scope and byte sharing stay with
//! their existing read-scope and verified-cache owners.

mod global;
mod permit;
mod queue;
mod state;
mod wait;

use std::{
    sync::{Arc, Condvar, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::resource_budget::{ResourceError, ResourcePool};

use super::leaf_schedule::{
    sweep_leaf_ranges, LeafRangeDemand, LeafScheduleError, LeafScheduler, SchedulerLimits,
    SweepBudget, SweepResult,
};
pub use global::global_leaf_admission;
pub use permit::LeafIoPermit;
use state::State;

#[derive(Debug, Clone, Copy)]
pub struct LeafAdmissionLimits {
    pub scheduler: SchedulerLimits,
    /// Waiting callers and issued owners combined.
    pub max_waiters: usize,
    /// The unknown host domain always has exactly one available activity slot.
    pub known_domain_inflight: usize,
    /// Cancellation and external resource releases are checked within 50 ms.
    pub wait_interval: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeafAdmissionSnapshot {
    pub callers: usize,
    pub selected: usize,
    pub active: usize,
    pub resource_busy_requeues: u64,
    pub domain_busy_polls: u64,
    pub completed_service_bytes: u128,
    pub completed_known_service_bytes: u128,
    pub completed_unknown_service_bytes: u128,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum LeafAdmissionError {
    #[error("leaf admission limits are invalid")]
    InvalidLimits,
    #[error("leaf admission caller budget is exhausted")]
    CallerLimit,
    #[error("leaf admission caller cancelled")]
    Cancelled,
    #[error("leaf admission caller deadline expired")]
    DeadlineExceeded,
    #[error("leaf admission clock is outside the supported Unix millisecond range")]
    Clock,
    #[error("leaf admission subscription identifiers are exhausted")]
    IdentifierExhausted,
    #[error("leaf admission resource pool is retired")]
    Retired,
    #[error("leaf admission service-byte accounting exceeds u64")]
    AccountingOverflow,
    #[error("reported actual service is below already recorded service")]
    ServiceBelowRecorded,
    #[error(transparent)]
    Schedule(Arc<LeafScheduleError>),
    #[error("{0}")]
    Resource(#[source] Arc<ResourceError>),
    #[error("leaf input control failed: {0}")]
    Control(#[source] Arc<std::io::Error>),
}

impl From<LeafScheduleError> for LeafAdmissionError {
    fn from(error: LeafScheduleError) -> Self {
        Self::Schedule(Arc::new(error))
    }
}

impl From<ResourceError> for LeafAdmissionError {
    fn from(error: ResourceError) -> Self {
        Self::Resource(Arc::new(error))
    }
}

#[derive(Clone)]
pub struct LeafAdmission {
    inner: Arc<Inner>,
}

struct Inner {
    limits: LeafAdmissionLimits,
    pool: ResourcePool,
    state: Mutex<State>,
    changed: Condvar,
}

impl LeafAdmission {
    /// Accepts a real pool, including the process-wide production resource pool.
    pub fn new(
        pool: ResourcePool,
        limits: LeafAdmissionLimits,
    ) -> Result<Self, LeafAdmissionError> {
        if limits.max_waiters == 0
            || limits.max_waiters > limits.scheduler.max_consumers
            || limits.known_domain_inflight == 0
            || limits.known_domain_inflight > limits.max_waiters
            || limits.wait_interval.is_zero()
            || limits.wait_interval > Duration::from_millis(50)
        {
            return Err(LeafAdmissionError::InvalidLimits);
        }
        let scheduler = LeafScheduler::new(limits.scheduler)?;
        Ok(Self {
            inner: Arc::new(Inner {
                limits,
                pool,
                state: Mutex::new(State::new(scheduler)),
                changed: Condvar::new(),
            }),
        })
    }

    pub fn snapshot(&self) -> LeafAdmissionSnapshot {
        self.inner
            .state
            .lock()
            .expect("leaf admission state poisoned")
            .snapshot()
    }

    /// Interval-sweep budget bounded by the admission scheduler limits.
    pub fn sweep_budget(&self) -> SweepBudget {
        let limits = self.inner.limits.scheduler;
        SweepBudget {
            max_inputs: limits.max_consumers,
            max_fragments: limits.max_work_items,
            max_output_links: limits.max_consumers.saturating_mul(limits.max_work_items),
        }
    }

    /// Decompose overlapping leaf-range demands into elementary intervals under
    /// this admission instance's scheduler budget.
    pub fn plan_demands(
        &self,
        inputs: &[LeafRangeDemand],
    ) -> Result<SweepResult, LeafScheduleError> {
        sweep_leaf_ranges(inputs, self.sweep_budget())
    }
}

fn unix_ms() -> Result<u64, LeafAdmissionError> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| LeafAdmissionError::Clock)?;
    u64::try_from(elapsed.as_millis()).map_err(|_| LeafAdmissionError::Clock)
}
