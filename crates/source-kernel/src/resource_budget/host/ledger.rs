use std::time::Instant;

use super::super::{ResourcePool, Resources, State};

impl ResourcePool {
    pub(in crate::resource_budget) fn limits_locked(&self, state: &mut State) -> Resources {
        let mut limits = self.0.limits;
        if let Some(headroom) = &self.0.host_headroom {
            let growth = state
                .host_charges
                .remaining(headroom(), state.current.bytes);
            limits.bytes = limits.bytes.min(state.current.bytes.saturating_add(growth));
            limits.metadata = limits.metadata.min(
                state
                    .current
                    .metadata
                    .saturating_add(limits.bytes.saturating_sub(state.current.bytes)),
            );
        }
        limits
    }

    pub(in crate::resource_budget) fn apply_usage(
        &self,
        state: &mut State,
        next: Resources,
        recent: &mut RecentGrant,
    ) {
        if self.0.host_headroom.is_some() {
            if next.bytes < state.current.bytes {
                self.limits_locked(state);
                state
                    .host_charges
                    .release(recent, state.current.bytes - next.bytes, next.bytes);
            } else {
                state
                    .host_charges
                    .grant(recent, next.bytes - state.current.bytes);
            }
        }
        state.current = next;
        state.peak = state.peak.maximum(next);
    }
}

/// Physical/RSS and commit/private bytes are independent constraints.
#[derive(Clone, Copy)]
pub(in crate::resource_budget) struct HostObservation {
    pub at: Instant,
    pub growth: [u64; 2],
    pub usage: [u64; 2],
}

#[derive(Default)]
pub(in crate::resource_budget) struct HostCharges {
    last: Option<HostObservation>,
    pending: [u64; 2],
    settled_at: [Option<Instant>; 2],
    observed_released: [u64; 2],
}

#[derive(Default)]
pub(in crate::resource_budget) struct RecentGrant {
    settled_at: [Option<Instant>; 2],
    bytes: [u64; 2],
}

impl HostCharges {
    pub fn remaining(&mut self, sample: Option<HostObservation>, current: u64) -> u64 {
        let Some(sample) = sample else { return 0 };
        match self.last {
            Some(last) if sample.at < last.at => return 0,
            Some(last) if sample.at > last.at => {
                for (i, charge) in self.pending.iter_mut().enumerate() {
                    // A refresh alone does not prove allocations were touched.
                    // Reconcile only measured movement, never give credit for
                    // more than the live ledger or accumulate unused credit.
                    if *charge > 0 && sample.usage[i] > last.usage[i] {
                        self.settled_at[i] = Some(sample.at);
                    }
                    let lost = last.usage[i]
                        .saturating_sub(sample.usage[i])
                        .saturating_sub(self.observed_released[i]);
                    self.observed_released[i] = 0;
                    *charge = charge
                        .saturating_add(lost)
                        .saturating_sub(sample.usage[i].saturating_sub(last.usage[i]))
                        .min(current);
                }
            }
            None => self.pending = [current; 2],
            _ => {}
        }
        self.last = Some(sample);
        sample.growth[0]
            .saturating_sub(self.pending[0])
            .min(sample.growth[1].saturating_sub(self.pending[1]))
    }

    pub fn grant(&mut self, recent: &mut RecentGrant, bytes: u64) {
        if self.last.is_none() || bytes == 0 {
            return;
        }
        for (i, pending) in self.pending.iter_mut().enumerate() {
            if recent.settled_at[i] != self.settled_at[i] {
                recent.settled_at[i] = self.settled_at[i];
                recent.bytes[i] = 0;
            }
            recent.bytes[i] = recent.bytes[i].saturating_add(bytes);
            *pending = pending.saturating_add(bytes);
        }
    }

    pub fn release(&mut self, recent: &mut RecentGrant, bytes: u64, current: u64) {
        // Grants newer than the last observed increase definitely were not
        // settled by the ledger. For older grants, don't assume a release
        // removes the pending part rather than the already observed part.
        for (i, pending) in self.pending.iter_mut().enumerate() {
            // At least this much of the release was already in the observed
            // part: even assigning every pending byte to it cannot cover it.
            // When the next sample falls, do not debit that known release
            // again as if remaining allocations had lost residency.
            self.observed_released[i] =
                self.observed_released[i].saturating_add(bytes.saturating_sub(*pending));
            let refund = if recent.settled_at[i] == self.settled_at[i] {
                let refund = bytes.min(recent.bytes[i]);
                recent.bytes[i] -= refund;
                refund
            } else {
                0
            };
            *pending = pending.saturating_sub(refund).min(current);
        }
    }
}
