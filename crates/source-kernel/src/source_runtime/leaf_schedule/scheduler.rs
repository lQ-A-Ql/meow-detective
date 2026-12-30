use std::collections::BTreeMap;

use domain::structure::ByteRange;

use crate::resource_budget::Resources;

use super::{
    drr::DomainQueue, model::Work, HostIoDomainId, LeafInterval, LeafRangeDemand,
    LeafScheduleError, LeafTicketStatus, LeafWorkRequest, SchedulerLimits, SweepBudget, TicketId,
};

type WorkIndex = (HostIoDomainId, String, ByteRange);

/// Single-owner state machine. No internal locks, I/O, clocks, or worker threads.
pub(crate) struct LeafScheduler {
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

    pub(crate) fn sweep_budget(&self) -> SweepBudget {
        Self::sweep_budget_for(self.limits)
    }

    pub(crate) fn sweep_budget_for(limits: SchedulerLimits) -> SweepBudget {
        SweepBudget {
            max_inputs: limits.max_consumers,
            max_fragments: limits.max_work_items,
            max_output_links: limits.max_consumers.saturating_mul(limits.max_work_items),
        }
    }

    /// Decompose overlapping range demands for `domain` into elementary
    /// intervals and submit them atomically with respect to capacity and
    /// conflict validation so partial batches are never enqueued.
    pub(crate) fn submit_swept(
        &mut self,
        domain: HostIoDomainId,
        inputs: &[LeafRangeDemand],
        budget: SweepBudget,
        resources: Resources,
    ) -> Result<Vec<(LeafInterval, TicketId)>, LeafScheduleError> {
        let swept = super::sweep_leaf_ranges(inputs, budget)?;
        self.preflight_swept(&domain, &swept.intervals, resources)?;
        let mut scheduled = Vec::with_capacity(swept.intervals.len());
        for interval in swept.intervals {
            let mut ticket_id = None;
            for consumer in &interval.consumers {
                let id = self.submit(LeafWorkRequest {
                    domain: domain.clone(),
                    key: interval.key.clone(),
                    range: interval.range,
                    consumer: consumer.clone(),
                    estimated_service_bytes: interval.range.length(),
                    resources,
                })?;
                if let Some(existing) = ticket_id {
                    assert_eq!(existing, id, "swept interval shares one scheduler ticket");
                } else {
                    ticket_id = Some(id);
                }
            }
            if let Some(id) = ticket_id {
                scheduled.push((interval, id));
            }
        }
        Ok(scheduled)
    }

    fn preflight_swept(
        &self,
        domain: &HostIoDomainId,
        intervals: &[LeafInterval],
        resources: Resources,
    ) -> Result<(), LeafScheduleError> {
        let mut new_items = 0usize;
        let mut new_consumers = 0usize;
        for interval in intervals {
            let key = (domain.clone(), interval.key.id().into(), interval.range);
            if let Some(id) = self.index.get(&key) {
                let work = &self.items[id];
                if work.request.key != interval.key
                    || work.request.estimated_service_bytes != interval.range.length()
                    || resource_tuple(work.request.resources) != resource_tuple(resources)
                {
                    return Err(LeafScheduleError::WorkConflict);
                }
                for consumer in &interval.consumers {
                    if let Some(known) = work.consumers.get(&consumer.target) {
                        if known != consumer {
                            return Err(LeafScheduleError::ConsumerConflict);
                        }
                    } else {
                        new_consumers += 1;
                    }
                }
            } else {
                new_items += 1;
                new_consumers += interval.consumers.len();
            }
        }
        if new_items > 0
            && !self.domains.contains_key(domain)
            && self.domains.len() >= self.limits.max_domains
        {
            return Err(LeafScheduleError::BudgetExceeded("scheduler_domains"));
        }
        if self.items.len().saturating_add(new_items) > self.limits.max_work_items {
            return Err(LeafScheduleError::BudgetExceeded("scheduler_work_items"));
        }
        if self.consumers.saturating_add(new_consumers) > self.limits.max_consumers {
            return Err(LeafScheduleError::BudgetExceeded("scheduler_consumers"));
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

#[cfg(test)]
#[path = "../../../tests/unit/leaf_schedule_helpers.rs"]
mod tests;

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
