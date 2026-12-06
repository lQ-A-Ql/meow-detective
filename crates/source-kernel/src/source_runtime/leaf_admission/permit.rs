use std::sync::atomic::AtomicBool;

use domain::structure::ByteRange;

use crate::{
    resource_budget::ResourcePermit,
    source_runtime::leaf_schedule::{ConsumerTarget, HostIoDomainId, LeafReadKey, ReadyTicket},
};

use super::{state::Subscription, unix_ms, wait::check_active, LeafAdmission, LeafAdmissionError};

/// Drop settles recorded physical service even after an I/O error or unwind.
#[must_use]
pub struct LeafIoPermit<'cancel> {
    admission: LeafAdmission,
    id: Subscription,
    ticket: ReadyTicket,
    target: ConsumerTarget,
    resource: Option<ResourcePermit>,
    recorded: u64,
    cancel: &'cancel AtomicBool,
    deadline: Option<u64>,
}

impl<'cancel> LeafIoPermit<'cancel> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        admission: LeafAdmission,
        id: Subscription,
        ticket: ReadyTicket,
        target: ConsumerTarget,
        resource: ResourcePermit,
        cancel: &'cancel AtomicBool,
        deadline: Option<u64>,
    ) -> Self {
        Self {
            admission,
            id,
            ticket,
            target,
            resource: Some(resource),
            recorded: 0,
            cancel,
            deadline,
        }
    }

    pub fn key(&self) -> &LeafReadKey {
        &self.ticket.key
    }

    pub fn range(&self) -> ByteRange {
        self.ticket.range
    }

    pub fn domain(&self) -> &HostIoDomainId {
        &self.ticket.domain
    }

    pub fn consumer_target(&self) -> &ConsumerTarget {
        &self.target
    }

    /// Call before each physical read; an issued ticket still settles on Drop.
    pub fn check_active(&self) -> Result<(), LeafAdmissionError> {
        let result = self
            .deadline
            .map_or(Ok(0), |_| unix_ms())
            .and_then(|now| check_active(self.cancel, self.deadline, now));
        if let Err(error) = &result {
            self.admission
                .inner
                .state
                .lock()
                .expect("leaf admission state poisoned")
                .fail(self.id, error.clone());
            self.admission.inner.changed.notify_all();
        }
        result
    }

    pub fn record_service_bytes(&mut self, bytes: u64) -> Result<(), LeafAdmissionError> {
        self.recorded = self
            .recorded
            .checked_add(bytes)
            .ok_or(LeafAdmissionError::AccountingOverflow)?;
        Ok(())
    }

    pub fn recorded_service_bytes(&self) -> u64 {
        self.recorded
    }

    pub fn finish(mut self, actual_service_bytes: u64) -> Result<(), LeafAdmissionError> {
        if actual_service_bytes < self.recorded {
            return Err(LeafAdmissionError::ServiceBelowRecorded);
        }
        self.recorded = actual_service_bytes;
        self.release();
        Ok(())
    }

    fn release(&mut self) {
        let Some(resource) = self.resource.take() else {
            return;
        };
        // Release the actual resource vector outside the scheduler state lock.
        drop(resource);
        self.admission
            .inner
            .state
            .lock()
            .expect("leaf admission state poisoned")
            .complete(self.id, self.recorded);
        self.admission.inner.changed.notify_all();
    }
}

impl Drop for LeafIoPermit<'_> {
    fn drop(&mut self) {
        self.release();
    }
}
