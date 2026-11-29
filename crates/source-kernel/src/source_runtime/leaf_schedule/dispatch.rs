use super::{
    scheduler::work_index, HostIoDomainId, LeafScheduleError, LeafScheduler, ReadyPoll, TicketId,
};

impl LeafScheduler {
    /// Returns immediately, with no resource acquisition. An empty result with
    /// `needs_poll` lets the caller yield after its explicit step budget.
    pub fn poll_ready(&mut self, domain: &HostIoDomainId, now_unix_ms: u64) -> ReadyPoll {
        let expired = self.expire(now_unix_ms);
        let selected = self
            .domains
            .get_mut(domain)
            .and_then(|queue| queue.select(&self.items, self.limits.max_poll_steps));
        let ticket = selected.map(|(id, charge)| {
            let work = self.items.get_mut(&id).expect("selected work exists");
            let ticket = work.ready(id, charge.priority, charge.goal.clone());
            assert!(work.charge.replace(charge).is_none(), "work was queued");
            ticket
        });
        let needs_poll = self
            .domains
            .get(domain)
            .is_some_and(|queue| queue.has_pending());
        ReadyPoll {
            ticket,
            expired,
            needs_poll,
        }
    }

    /// Reports actual physical service, including failed/retried helper bytes.
    /// Completion is exactly once; a cancelled issued ticket still needs this.
    pub fn complete(
        &mut self,
        id: TicketId,
        actual_service_bytes: u64,
    ) -> Result<(), LeafScheduleError> {
        let work = self
            .items
            .get(&id)
            .ok_or(LeafScheduleError::UnknownTicket)?;
        let charge = work.charge.as_ref().ok_or(LeafScheduleError::NotIssued)?;
        let domain = work.request.domain.clone();
        self.domains
            .get_mut(&domain)
            .expect("issued domain exists")
            .settle(charge, actual_service_bytes);
        let work = self.items.remove(&id).expect("completed work exists");
        self.consumers -= work.consumers.len();
        let key = work_index(&work.request);
        if self.index.get(&key) == Some(&id) {
            self.index.remove(&key);
        }
        self.prune_domain(&domain);
        Ok(())
    }

    /// Resource admission declined before I/O: refund the estimate, then queue
    /// using current consumers. No synthetic physical service is recorded.
    pub fn retry_admission(&mut self, id: TicketId) -> Result<(), LeafScheduleError> {
        let work = self
            .items
            .get_mut(&id)
            .ok_or(LeafScheduleError::UnknownTicket)?;
        let charge = work.charge.take().ok_or(LeafScheduleError::NotIssued)?;
        let domain = work.request.domain.clone();
        let queue = self.domains.get_mut(&domain).expect("issued domain exists");
        queue.settle(&charge, 0);
        if let Some((priority, goal)) = work.owner() {
            queue.enqueue(id, priority, goal, true);
        } else {
            self.items.remove(&id);
            self.prune_domain(&domain);
        }
        Ok(())
    }
}
