use std::collections::BTreeMap;

use domain::structure::{ByteRange, ReadPriority};

use crate::resource_budget::Resources;

use super::{ConsumerTarget, GoalId, HostIoDomainId, LeafReadKey, LeafScheduleError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafConsumer {
    pub target: ConsumerTarget,
    pub priority: ReadPriority,
    /// Absolute caller-clock milliseconds. Equality with `now` is expired.
    pub deadline_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
pub struct SchedulerLimits {
    pub max_domains: usize,
    pub max_work_items: usize,
    pub max_consumers: usize,
    pub max_poll_steps: usize,
}

impl SchedulerLimits {
    pub(super) fn validate(self) -> Result<(), LeafScheduleError> {
        for (name, value) in [
            ("domains", self.max_domains),
            ("work_items", self.max_work_items),
            ("consumers", self.max_consumers),
            ("poll_steps", self.max_poll_steps),
        ] {
            if value == 0 || value > u32::MAX as usize {
                return Err(LeafScheduleError::InvalidLimit(name));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct LeafWorkRequest {
    pub domain: HostIoDomainId,
    pub key: LeafReadKey,
    pub range: ByteRange,
    pub consumer: LeafConsumer,
    pub estimated_service_bytes: u64,
    pub resources: Resources,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TicketId(pub(super) u64);

impl TicketId {
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Scheduling selection only; this is never a resource or read permit.
#[derive(Debug, Clone)]
pub struct ReadyTicket {
    pub id: TicketId,
    pub domain: HostIoDomainId,
    pub key: LeafReadKey,
    pub range: ByteRange,
    pub priority: ReadPriority,
    pub charged_goal: GoalId,
    pub consumers: Vec<LeafConsumer>,
    pub next_consumer_deadline_unix_ms: Option<u64>,
    pub estimated_service_bytes: u64,
    pub resources: Resources,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsumerChange {
    pub ticket_id: TicketId,
    pub target: ConsumerTarget,
    pub issued: bool,
    pub all_cancelled: bool,
    pub remaining_priority: Option<ReadPriority>,
}

#[derive(Debug, Clone)]
pub struct ReadyPoll {
    pub ticket: Option<ReadyTicket>,
    pub expired: Vec<ConsumerChange>,
    /// Queued work remains after the bounded DRR step allowance.
    pub needs_poll: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafTicketStatus {
    pub issued: bool,
    pub consumers: Vec<LeafConsumer>,
    pub priority: Option<ReadPriority>,
    pub next_consumer_deadline_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalSnapshot {
    pub goal: GoalId,
    pub deficit_bytes: i128,
    pub queued: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassSnapshot {
    pub priority: ReadPriority,
    pub deficit_bytes: i128,
    pub goals: Vec<GoalSnapshot>,
}

pub(super) struct Work {
    pub request: LeafWorkRequest,
    pub consumers: BTreeMap<ConsumerTarget, LeafConsumer>,
    pub charge: Option<super::drr::Charge>,
}

impl Work {
    /// Shared work is charged to the first goal at its highest live priority.
    pub fn owner(&self) -> Option<(ReadPriority, GoalId)> {
        self.consumers
            .values()
            .min_by_key(|consumer| (consumer.priority, consumer.target.goal()))
            .map(|consumer| (consumer.priority, consumer.target.goal().clone()))
    }

    pub fn deadline(&self) -> Option<u64> {
        self.consumers
            .values()
            .filter_map(|consumer| consumer.deadline_unix_ms)
            .min()
    }

    pub fn ready(&self, id: TicketId, priority: ReadPriority, goal: GoalId) -> ReadyTicket {
        ReadyTicket {
            id,
            domain: self.request.domain.clone(),
            key: self.request.key.clone(),
            range: self.request.range,
            priority,
            charged_goal: goal,
            consumers: self.consumers.values().cloned().collect(),
            next_consumer_deadline_unix_ms: self.deadline(),
            estimated_service_bytes: self.request.estimated_service_bytes,
            resources: self.request.resources,
        }
    }
}
