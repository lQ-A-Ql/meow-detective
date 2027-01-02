use super::super::completion_fence::PendingPublication;
use super::{Coordinator, PublicationQueues, RuntimeError};

impl Coordinator<'_> {
    pub(in crate::structure_runtime) fn advance_test_canonical(
        &mut self,
        pending: &mut Option<Box<PendingPublication>>,
    ) -> Result<bool, RuntimeError> {
        let mut queues = PublicationQueues::default();
        queues.canonical.extend(pending.take());
        let result = queues.advance(self, false, false);
        *pending = queues.canonical.pop_front();
        result
    }
}
