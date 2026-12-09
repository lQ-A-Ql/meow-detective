use super::*;
use crate::source_runtime::leaf_schedule::{LeafConsumer, LeafScheduleError};

impl LeafScheduler {
    pub(crate) fn update_consumer(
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
}
