use std::sync::atomic::{AtomicBool, Ordering};

use domain::structure::ByteRange;

use crate::{
    resource_budget::{ResourceError, ResourcePermit, Resources},
    source_runtime::leaf_schedule::{
        HostIoDomainId, LeafConsumer, LeafReadKey, LeafWorkRequest, ReadyTicket,
    },
};

use super::{state::Subscription, unix_ms, LeafAdmission, LeafAdmissionError, LeafIoPermit};

struct Registration<'a> {
    admission: &'a LeafAdmission,
    id: Subscription,
    armed: bool,
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.admission
                .inner
                .state
                .lock()
                .expect("leaf admission state poisoned")
                .depart(self.id);
            self.admission.inner.changed.notify_all();
        }
    }
}

impl LeafAdmission {
    #[allow(clippy::too_many_arguments)]
    pub fn acquire<'cancel>(
        &self,
        key: LeafReadKey,
        range: ByteRange,
        mut consumer: LeafConsumer,
        domain: HostIoDomainId,
        cancel: &'cancel AtomicBool,
        deadline_unix_ms: Option<u64>,
        mut resources: Resources,
        check: impl Fn() -> std::io::Result<()>,
    ) -> Result<LeafIoPermit<'cancel>, LeafAdmissionError> {
        let deadline = consumer
            .deadline_unix_ms
            .into_iter()
            .chain(deadline_unix_ms)
            .min();
        check_active(cancel, deadline, unix_ms()?)?;
        let pool = self
            .inner
            .pool
            .routed()
            .unwrap_or_else(|| self.inner.pool.clone());
        if !pool.active() {
            return Err(LeafAdmissionError::Retired);
        }
        resources.io_domains = domain.device_keys().len().max(1) as u64;
        // Pressure can recede while this caller queues. Only the configured
        // ceiling makes a request permanently impossible.
        validate_resources(resources, pool.static_limits())?;
        consumer.deadline_unix_ms = deadline;
        let id = self
            .inner
            .state
            .lock()
            .expect("leaf admission state poisoned")
            .register(
                LeafWorkRequest {
                    domain,
                    key,
                    range,
                    consumer,
                    estimated_service_bytes: range.length(),
                    resources,
                },
                self.inner.limits.max_waiters,
            )?;
        let mut registration = Registration {
            admission: self,
            id,
            armed: true,
        };
        self.inner.changed.notify_all();
        loop {
            let ticket = self.await_selection(id, cancel, deadline, &check)?;
            // No admission state lock is held while acquiring the real pool.
            match pool.try_acquire(ticket.resources, Some(cancel)) {
                Ok(resource) => {
                    let permit = self.activate(id, ticket, resource, cancel, deadline)?;
                    registration.armed = false;
                    return Ok(permit);
                }
                Err(ResourceError::Busy) => {
                    self.inner
                        .state
                        .lock()
                        .expect("leaf admission state poisoned")
                        .refund(id);
                    self.inner.changed.notify_all();
                    if !pool.active() {
                        return Err(LeafAdmissionError::Retired);
                    }
                    self.pause();
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn await_selection(
        &self,
        id: Subscription,
        cancel: &AtomicBool,
        deadline: Option<u64>,
        check: &impl Fn() -> std::io::Result<()>,
    ) -> Result<ReadyTicket, LeafAdmissionError> {
        loop {
            check().map_err(|error| LeafAdmissionError::Control(std::sync::Arc::new(error)))?;
            let mut state = self
                .inner
                .state
                .lock()
                .expect("leaf admission state poisoned");
            let now = unix_ms()?;
            check_active(cancel, deadline, now)?;
            state.expire(now);
            if let Some(error) = &state.callers[&id].failure {
                return Err(error.clone());
            }
            if let Some(ticket) = state.selected_for(id) {
                return Ok(ticket);
            }
            let domain = state.callers[&id].request.domain.clone();
            state.select(&domain, self.inner.limits.known_domain_inflight, now);
            self.inner.changed.notify_all();
            if let Some(ticket) = state.selected_for(id) {
                return Ok(ticket);
            }
            let duration = deadline
                .map(|end| std::time::Duration::from_millis(end.saturating_sub(now)))
                .map_or(self.inner.limits.wait_interval, |remaining| {
                    remaining.min(self.inner.limits.wait_interval)
                });
            drop(
                self.inner
                    .changed
                    .wait_timeout(state, duration)
                    .expect("leaf admission state poisoned")
                    .0,
            );
        }
    }

    fn activate<'cancel>(
        &self,
        id: Subscription,
        ticket: ReadyTicket,
        resource: ResourcePermit,
        cancel: &'cancel AtomicBool,
        deadline: Option<u64>,
    ) -> Result<LeafIoPermit<'cancel>, LeafAdmissionError> {
        let now = unix_ms()?;
        check_active(cancel, deadline, now)?;
        let mut state = self
            .inner
            .state
            .lock()
            .expect("leaf admission state poisoned");
        state.expire(now);
        if let Some(error) = &state.callers[&id].failure {
            return Err(error.clone());
        }
        let target = state.callers[&id].external_target.clone();
        let flight = state
            .flights
            .get_mut(&ticket.id)
            .expect("selected ticket exists");
        assert_eq!(flight.owner, id, "only selected caller activates");
        assert!(!flight.active, "selected ticket activates exactly once");
        flight.active = true;
        drop(state);
        Ok(LeafIoPermit::new(
            self.clone(),
            id,
            ticket,
            target,
            resource,
            cancel,
            deadline,
        ))
    }

    fn pause(&self) {
        let state = self
            .inner
            .state
            .lock()
            .expect("leaf admission state poisoned");
        drop(
            self.inner
                .changed
                .wait_timeout(state, self.inner.limits.wait_interval)
                .expect("leaf admission state poisoned"),
        );
    }
}

pub(super) fn check_active(
    cancel: &AtomicBool,
    deadline: Option<u64>,
    now: u64,
) -> Result<(), LeafAdmissionError> {
    if cancel.load(Ordering::Acquire) {
        return Err(LeafAdmissionError::Cancelled);
    }
    if deadline.is_some_and(|end| now >= end) {
        return Err(LeafAdmissionError::DeadlineExceeded);
    }
    Ok(())
}

fn validate_resources(request: Resources, limits: Resources) -> Result<(), LeafAdmissionError> {
    if let Some(error) = request.limit_violation(limits) {
        return Err(error.into());
    }
    Ok(())
}
