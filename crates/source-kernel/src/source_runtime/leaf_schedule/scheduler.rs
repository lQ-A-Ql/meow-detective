use std::collections::BTreeMap;

use domain::structure::ByteRange;

use crate::resource_budget::Resources;

use super::{
    drr::DomainQueue, model::Work, ClassSnapshot, HostIoDomainId, LeafScheduleError,
    LeafTicketStatus, LeafWorkRequest, SchedulerLimits, TicketId,
};

type WorkIndex = (HostIoDomainId, String, ByteRange);

/// Single-owner state machine. No internal locks, I/O, clocks, or worker threads.
pub struct LeafScheduler {
    pub(super) limits: SchedulerLimits,
    pub(super) domains: BTreeMap<HostIoDomainId, DomainQueue>,
    pub(super) items: BTreeMap<TicketId, Work>,
    pub(super) index: BTreeMap<WorkIndex, TicketId>,
    pub(super) consumers: usize,
    next_id: u64,
}

impl LeafScheduler {
    pub fn new(limits: SchedulerLimits) -> Result<Self, LeafScheduleError> {
        limits.validate()?;
        Ok(Self {
            limits,
            domains: BTreeMap::new(),
            items: BTreeMap::new(),
            index: BTreeMap::new(),
            consumers: 0,
            next_id: 0,
        })
    }

    pub fn submit(&mut self, request: LeafWorkRequest) -> Result<TicketId, LeafScheduleError> {
        if request.range.is_empty() || request.estimated_service_bytes == 0 {
            return Err(LeafScheduleError::EmptyRange);
        }
        let key = work_index(&request);
        if let Some(id) = self.index.get(&key).copied() {
            self.share(id, &request)?;
            return Ok(id);
        }
        self.check_capacity(&request.domain)?;
        let id = TicketId(
            self.next_id
                .checked_add(1)
                .ok_or(LeafScheduleError::IdentifierExhausted)?,
        );
        let consumers =
            BTreeMap::from([(request.consumer.target.clone(), request.consumer.clone())]);
        let work = Work {
            request,
            consumers,
            charge: None,
        };
        let (priority, goal) = work.owner().expect("new work has a consumer");
        self.domains
            .entry(work.request.domain.clone())
            .or_default()
            .enqueue(id, priority, goal, false);
        self.items.insert(id, work);
        self.index.insert(key, id);
        self.next_id = id.0;
        self.consumers += 1;
        Ok(id)
    }

    fn share(&mut self, id: TicketId, request: &LeafWorkRequest) -> Result<(), LeafScheduleError> {
        let work = &self.items[&id];
        if work.request.key != request.key
            || work.request.estimated_service_bytes != request.estimated_service_bytes
            || resource_tuple(work.request.resources) != resource_tuple(request.resources)
        {
            return Err(LeafScheduleError::WorkConflict);
        }
        if let Some(known) = work.consumers.get(&request.consumer.target) {
            return if known == &request.consumer {
                Ok(())
            } else {
                Err(LeafScheduleError::ConsumerConflict)
            };
        }
        if self.consumers >= self.limits.max_consumers {
            return Err(LeafScheduleError::BudgetExceeded("scheduler_consumers"));
        }
        let before = work.owner();
        self.items
            .get_mut(&id)
            .expect("shared work exists")
            .consumers
            .insert(request.consumer.target.clone(), request.consumer.clone());
        self.consumers += 1;
        self.reclassify(id, before);
        Ok(())
    }

    fn check_capacity(&self, domain: &HostIoDomainId) -> Result<(), LeafScheduleError> {
        for (full, label) in [
            (
                self.items.len() >= self.limits.max_work_items,
                "scheduler_work_items",
            ),
            (
                self.consumers >= self.limits.max_consumers,
                "scheduler_consumers",
            ),
            (
                !self.domains.contains_key(domain) && self.domains.len() >= self.limits.max_domains,
                "scheduler_domains",
            ),
        ] {
            if full {
                return Err(LeafScheduleError::BudgetExceeded(label));
            }
        }
        Ok(())
    }

    pub fn ticket_status(&self, id: TicketId) -> Option<LeafTicketStatus> {
        self.items.get(&id).map(|work| LeafTicketStatus {
            issued: work.charge.is_some(),
            consumers: work.consumers.values().cloned().collect(),
            priority: work.owner().map(|owner| owner.0),
            next_consumer_deadline_unix_ms: work.deadline(),
        })
    }

    pub fn domain_snapshot(&self, domain: &HostIoDomainId) -> Option<[ClassSnapshot; 3]> {
        self.domains.get(domain).map(DomainQueue::snapshot)
    }

    pub fn work_count(&self) -> usize {
        self.items.len()
    }

    pub fn consumer_count(&self) -> usize {
        self.consumers
    }

    pub(super) fn prune_domain(&mut self, domain: &HostIoDomainId) {
        if !self
            .items
            .values()
            .any(|work| &work.request.domain == domain)
        {
            self.domains.remove(domain);
        }
    }
}

pub(super) fn work_index(request: &LeafWorkRequest) -> WorkIndex {
    (
        request.domain.clone(),
        request.key.id().into(),
        request.range,
    )
}

fn resource_tuple(resources: Resources) -> (u64, u64, u64, u64, u64, u64, u64, u64) {
    (
        resources.bytes,
        resources.readers,
        resources.handles,
        resources.workers,
        resources.cpu,
        resources.metadata,
        resources.catalogs,
        resources.io_domains,
    )
}
