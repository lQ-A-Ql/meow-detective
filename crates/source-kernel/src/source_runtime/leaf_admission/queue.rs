use crate::source_runtime::leaf_schedule::{
    ConsumerTarget, LeafRangeDemand, LeafScheduleError, LeafWorkRequest, TicketId,
};

use super::{
    state::{Caller, State, Subscription},
    LeafAdmissionError,
};

impl State {
    pub fn register(
        &mut self,
        mut request: LeafWorkRequest,
        max_callers: usize,
    ) -> Result<Subscription, LeafAdmissionError> {
        if self.callers.len() >= max_callers {
            return Err(LeafAdmissionError::CallerLimit);
        }
        let id = self
            .next_subscription
            .checked_add(1)
            .ok_or(LeafAdmissionError::IdentifierExhausted)?;
        let external_target = request.consumer.target.clone();
        // A caller's cancellation belongs to this acquire, including concurrent
        // acquires carrying the same external goal/consumer/output identity.
        request.consumer.target = ConsumerTarget::new(
            external_target.goal().clone(),
            format!("leaf-admission:{id}"),
            external_target.target_id(),
        )?;
        let budget = self.scheduler.sweep_budget();
        let scheduled = self.scheduler.submit_swept(
            request.domain.clone(),
            &[LeafRangeDemand {
                key: request.key.clone(),
                range: request.range,
                consumer: request.consumer.clone(),
            }],
            budget,
            request.resources,
        )?;
        let (_, ticket) = scheduled
            .into_iter()
            .next()
            .ok_or(LeafScheduleError::EmptyRange)?;
        self.targets.insert(request.consumer.target.clone(), id);
        self.callers.insert(
            id,
            Caller {
                request,
                external_target,
                ticket,
                failure: None,
            },
        );
        self.next_subscription = id;
        Ok(id)
    }

    pub fn depart(&mut self, id: Subscription) {
        let caller = self.callers.remove(&id).expect("departing caller exists");
        self.scheduler
            .cancel_consumer(&caller.request.consumer.target);
        self.targets.remove(&caller.request.consumer.target);
        if self
            .flights
            .get(&caller.ticket)
            .is_some_and(|flight| flight.owner == id)
        {
            assert!(
                !self.flights[&caller.ticket].active,
                "active caller finishes through its permit"
            );
            self.scheduler
                .complete(caller.ticket, 0)
                .expect("selected ticket remains issued until owner departs");
            self.release_flight(caller.ticket);
            self.resubmit_waiters(caller.ticket);
        }
    }

    pub fn refund(&mut self, id: Subscription) {
        let ticket = self.callers[&id].ticket;
        assert_eq!(
            self.flights[&ticket].owner, id,
            "only selected owner refunds"
        );
        assert!(!self.flights[&ticket].active, "I/O has not started");
        if self
            .scheduler
            .ticket_status(ticket)
            .expect("issued ticket exists")
            .consumers
            .is_empty()
        {
            self.scheduler
                .complete(ticket, 0)
                .expect("cancelled issued ticket completes");
        } else {
            self.scheduler
                .retry_admission(ticket)
                .expect("selected resource request remains issued");
        }
        self.release_flight(ticket);
        self.busy_requeues = self
            .busy_requeues
            .checked_add(1)
            .expect("busy counter exhausted");
    }

    pub fn complete(&mut self, id: Subscription, actual: u64) {
        let caller = self.callers.remove(&id).expect("completing caller exists");
        assert_eq!(
            self.flights[&caller.ticket].owner, id,
            "only owner completes I/O"
        );
        assert!(
            self.flights[&caller.ticket].active,
            "I/O permit was admitted"
        );
        self.scheduler
            .complete(caller.ticket, actual)
            .expect("active ticket completes exactly once");
        self.release_flight(caller.ticket);
        self.targets.remove(&caller.request.consumer.target);
        self.completed_bytes = self
            .completed_bytes
            .checked_add(u128::from(actual))
            .expect("completed service counter exhausted");
        if caller.request.domain.as_known().is_some() {
            self.completed_known_bytes = self
                .completed_known_bytes
                .checked_add(u128::from(actual))
                .expect("known-domain service counter exhausted");
        }
        self.resubmit_waiters(caller.ticket);
    }

    fn resubmit_waiters(&mut self, ticket: TicketId) {
        // Admission returns no bytes to other callers. Cache owners share data;
        // remaining uncached callers must re-enter DRR for their own actual I/O.
        let remaining = self
            .callers
            .iter()
            .filter(|(_, waiting)| waiting.ticket == ticket && waiting.failure.is_none())
            .map(|(subscription, _)| *subscription)
            .collect::<Vec<_>>();
        for subscription in remaining {
            let waiting = self
                .callers
                .get_mut(&subscription)
                .expect("waiting caller exists");
            match self.scheduler.submit(waiting.request.clone()) {
                Ok(ticket) => waiting.ticket = ticket,
                Err(error) => waiting.failure = Some(error.into()),
            }
        }
    }
}
