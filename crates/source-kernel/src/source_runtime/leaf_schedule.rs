//! Pure leaf-read sharing, bounded interval sweeping, and host-domain scheduling.
//! Callers own clocks, cancellation propagation, resource admission, and I/O.

mod dispatch;
mod drr;
mod identity;
mod membership;
mod model;
mod scheduler;
mod sweep;

pub use identity::{ConsumerTarget, GoalId, HostIoDomainId, LeafReadIdentity, LeafReadKey};
pub use model::{
    ClassSnapshot, ConsumerChange, GoalSnapshot, LeafConsumer, LeafTicketStatus, LeafWorkRequest,
    ReadyPoll, ReadyTicket, SchedulerLimits, TicketId,
};
pub(crate) use scheduler::LeafScheduler;
pub use sweep::{sweep_leaf_ranges, LeafInterval, LeafRangeDemand, SweepBudget, SweepResult};

/// Shared with the existing process resource-budget unit.
pub const LEAF_QUANTUM_BYTES: u64 = crate::resource_budget::MIB;

#[derive(Debug, thiserror::Error)]
pub enum LeafScheduleError {
    #[error("leaf identity field is invalid: {0}")]
    InvalidIdentity(&'static str),
    #[error("leaf schedule limit is invalid: {0}")]
    InvalidLimit(&'static str),
    #[error("leaf schedule budget exceeded: {0}")]
    BudgetExceeded(&'static str),
    #[error("leaf ranges must be nonempty")]
    EmptyRange,
    #[error("a consumer identity has conflicting metadata")]
    ConsumerConflict,
    #[error("shared leaf work has conflicting service or resource estimates")]
    WorkConflict,
    #[error("leaf ticket is unknown")]
    UnknownTicket,
    #[error("leaf ticket has not been issued")]
    NotIssued,
    #[error("leaf schedule identifier space is exhausted")]
    IdentifierExhausted,
    #[error(transparent)]
    Range(#[from] domain::structure::ByteRangeError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Backing(#[from] domain::structure::ViewModelError),
}

#[cfg(test)]
#[path = "../../tests/unit/leaf_schedule.rs"]
mod tests;
