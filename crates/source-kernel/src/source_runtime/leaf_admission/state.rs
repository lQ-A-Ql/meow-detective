use std::collections::BTreeMap;

use crate::source_runtime::leaf_schedule::{
    ConsumerTarget, HostIoDomainId, LeafScheduler, LeafWorkRequest, ReadyTicket, TicketId,
};

use super::{LeafAdmissionError, LeafAdmissionSnapshot};

pub(super) type Subscription = u64;

pub(super) struct Caller {
    pub request: LeafWorkRequest,
    pub external_target: ConsumerTarget,
    pub ticket: TicketId,
    pub failure: Option<LeafAdmissionError>,
}

pub(super) struct Flight {
    pub owner: Subscription,
    pub ticket: ReadyTicket,
    pub active: bool,
}

pub(super) struct State {
    pub scheduler: LeafScheduler,
    pub callers: BTreeMap<Subscription, Caller>,
    pub flights: BTreeMap<TicketId, Flight>,
    pub targets: BTreeMap<ConsumerTarget, Subscription>,
    pub domain_inflight: BTreeMap<HostIoDomainId, usize>,
    pub next_subscription: Subscription,
    pub busy_requeues: u64,
    pub completed_bytes: u128,
}

impl State {
    pub fn new(scheduler: LeafScheduler) -> Self {
        Self {
            scheduler,
            callers: BTreeMap::new(),
            flights: BTreeMap::new(),
            targets: BTreeMap::new(),
            domain_inflight: BTreeMap::new(),
            next_subscription: 0,
            busy_requeues: 0,
            completed_bytes: 0,
        }
    }

    pub fn snapshot(&self) -> LeafAdmissionSnapshot {
        LeafAdmissionSnapshot {
            callers: self.callers.len(),
            selected: self
                .flights
                .values()
                .filter(|flight| !flight.active)
                .count(),
            active: self.flights.values().filter(|flight| flight.active).count(),
            resource_busy_requeues: self.busy_requeues,
            completed_service_bytes: self.completed_bytes,
        }
    }

    pub fn expire(&mut self, now: u64) {
        let changes = self.scheduler.expire(now);
        for change in changes {
            if let Some(id) = self.targets.get(&change.target) {
                let caller = self.callers.get_mut(id).expect("indexed caller exists");
                caller
                    .failure
                    .get_or_insert(LeafAdmissionError::DeadlineExceeded);
            }
        }
    }

    pub fn select(&mut self, domain: &HostIoDomainId, known_limit: usize, now: u64) {
        let limit = if domain.as_known().is_some() {
            known_limit
        } else {
            1
        };
        if self.domain_inflight.get(domain).copied().unwrap_or(0) >= limit {
            return;
        }
        let poll = self.scheduler.poll_ready(domain, now);
        for change in poll.expired {
            if let Some(id) = self.targets.get(&change.target) {
                self.callers
                    .get_mut(id)
                    .expect("indexed caller exists")
                    .failure
                    .get_or_insert(LeafAdmissionError::DeadlineExceeded);
            }
        }
        let Some(ticket) = poll.ticket else {
            return;
        };
        let owner = ticket
            .consumers
            .iter()
            .filter(|consumer| {
                consumer.priority == ticket.priority
                    && consumer.target.goal() == &ticket.charged_goal
            })
            .filter_map(|consumer| self.targets.get(&consumer.target))
            .find(|id| self.callers[id].failure.is_none())
            .copied()
            .expect("selected ticket has a live owning caller");
        *self.domain_inflight.entry(domain.clone()).or_default() += 1;
        let flight = Flight {
            owner,
            ticket,
            active: false,
        };
        assert!(self.flights.insert(flight.ticket.id, flight).is_none());
    }

    pub fn selected_for(&self, id: Subscription) -> Option<ReadyTicket> {
        let caller = &self.callers[&id];
        self.flights
            .get(&caller.ticket)
            .filter(|flight| flight.owner == id && !flight.active)
            .map(|flight| flight.ticket.clone())
    }

    pub fn fail(&mut self, id: Subscription, failure: LeafAdmissionError) {
        let caller = self.callers.get_mut(&id).expect("caller exists");
        caller.failure.get_or_insert(failure);
        self.scheduler
            .cancel_consumer(&caller.request.consumer.target);
    }

    pub fn release_flight(&mut self, ticket: TicketId) {
        let flight = self.flights.remove(&ticket).expect("issued flight exists");
        let count = self
            .domain_inflight
            .get_mut(&flight.ticket.domain)
            .expect("issued host domain exists");
        *count = count.checked_sub(1).expect("issued host count is nonzero");
        if *count == 0 {
            self.domain_inflight.remove(&flight.ticket.domain);
        }
    }
}
