use domain::structure::ReadPriority;

use super::{
    scheduler::work_index, ConsumerChange, ConsumerTarget, GoalId, LeafConsumer, LeafScheduleError,
    LeafScheduler, TicketId,
};

impl LeafScheduler {
    /// Cancels only this subscription/output target, across its leaf fragments.
    pub fn cancel_consumer(&mut self, target: &ConsumerTarget) -> Vec<ConsumerChange> {
        let ids = self
            .items
            .iter()
            .filter_map(|(id, work)| work.consumers.contains_key(target).then_some(*id))
            .collect::<Vec<_>>();
        ids.into_iter()
            .map(|id| self.remove_consumer(id, target))
            .collect()
    }

    /// Call explicitly before acting on an issued ticket after a clock advance.
    pub fn expire(&mut self, now_unix_ms: u64) -> Vec<ConsumerChange> {
        let expired = self
            .items
            .iter()
            .flat_map(|(id, work)| {
                work.consumers.values().filter_map(move |consumer| {
                    consumer
                        .deadline_unix_ms
                        .is_some_and(|deadline| deadline <= now_unix_ms)
                        .then_some((*id, consumer.target.clone()))
                })
            })
            .collect::<Vec<_>>();
        expired
            .into_iter()
            .map(|(id, target)| self.remove_consumer(id, &target))
            .collect()
    }

    pub fn update_consumer(
        &mut self,
        id: TicketId,
        consumer: LeafConsumer,
    ) -> Result<(), LeafScheduleError> {
        let work = self
            .items
            .get_mut(&id)
            .ok_or(LeafScheduleError::UnknownTicket)?;
        if !work.consumers.contains_key(&consumer.target) {
            return Err(LeafScheduleError::ConsumerConflict);
        }
        let before = work.owner();
        work.consumers.insert(consumer.target.clone(), consumer);
        self.reclassify(id, before);
        Ok(())
    }

    fn remove_consumer(&mut self, id: TicketId, target: &ConsumerTarget) -> ConsumerChange {
        let work = self.items.get_mut(&id).expect("consumer's work exists");
        let before = work.owner();
        assert!(work.consumers.remove(target).is_some(), "consumer exists");
        self.consumers -= 1;
        let all_cancelled = work.consumers.is_empty();
        let issued = work.charge.is_some();
        let remaining_priority = work.owner().map(|owner| owner.0);
        let domain = work.request.domain.clone();
        if all_cancelled {
            let key = work_index(&work.request);
            if self.index.get(&key) == Some(&id) {
                self.index.remove(&key);
            }
        }
        self.reclassify(id, before);
        if all_cancelled && !issued {
            self.items.remove(&id);
            self.prune_domain(&domain);
        }
        ConsumerChange {
            ticket_id: id,
            target: target.clone(),
            issued,
            all_cancelled,
            remaining_priority,
        }
    }

    pub(super) fn reclassify(&mut self, id: TicketId, before: Option<(ReadPriority, GoalId)>) {
        let work = &self.items[&id];
        if work.charge.is_some() || before == work.owner() {
            return;
        }
        let domain = self
            .domains
            .get_mut(&work.request.domain)
            .expect("work's domain exists");
        if let Some((priority, goal)) = before {
            domain.remove(id, priority, &goal);
        }
        if let Some((priority, goal)) = work.owner() {
            domain.enqueue(id, priority, goal, false);
        }
    }
}
