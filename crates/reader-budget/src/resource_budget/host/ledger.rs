use std::time::Instant;

use super::super::{ResourcePool, ResourceProfile, Resources, State};

impl ResourcePool {
    pub(in crate::resource_budget) fn limits_locked(&self, state: &mut State) -> Resources {
        self.limits_with_diag_locked(state).0
    }

    pub(in crate::resource_budget) fn limits_with_diag_locked(
        &self,
        state: &mut State,
    ) -> (Resources, Option<HostChargeSnapshot>) {
        let mut limits = self.0.limits;
        let host_diag = self.0.host_headroom.as_ref().map(|headroom| {
            let (growth, snapshot) = state
                .host_charges
                .remaining_with_diag(headroom(), state.current.bytes);
            limits.bytes = limits.bytes.min(state.current.bytes.saturating_add(growth));
            limits.metadata = limits.metadata.min(
                state
                    .current
                    .metadata
                    .saturating_add(limits.bytes.saturating_sub(state.current.bytes)),
            );
            snapshot
        });
        (limits, host_diag)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::resource_budget) fn log_admission_busy(
        &self,
        request: Resources,
        current: Resources,
        proposed: Resources,
        limits: Resources,
        host_diag: Option<HostChargeSnapshot>,
        active: bool,
        caller: &'static std::panic::Location<'static>,
    ) {
        let limiting_factor =
            limiting_factor(current, proposed, self.0.limits, limits, host_diag, active);
        let (
            profile,
            resident_target_headroom,
            physical_headroom,
            commit_headroom,
            pending_physical,
            pending_commit,
            effective_resident_target_headroom,
            effective_physical_headroom,
            effective_commit_headroom,
        ) = match host_diag {
            Some(diag) => (
                diag.profile.map(|profile| format!("{profile:?}")),
                diag.resident_target_headroom,
                diag.physical_headroom,
                diag.commit_headroom,
                diag.pending[0],
                diag.pending[1],
                diag.effective_resident_target_headroom,
                diag.effective_physical_headroom,
                diag.effective_commit_headroom,
            ),
            None => (None, None, None, None, 0, 0, None, None, None),
        };
        tracing::debug!(
            has_parent = self.0.parent.is_some(),
            profile = ?profile,
            static_limit_bytes = self.0.limits.bytes,
            limits_bytes = limits.bytes,
            current_bytes = current.bytes,
            requested_bytes = request.bytes,
            proposed_bytes = proposed.bytes,
            resident_target_headroom = ?resident_target_headroom,
            physical_headroom = ?physical_headroom,
            commit_headroom = ?commit_headroom,
            pending_physical,
            pending_commit,
            effective_resident_target_headroom = ?effective_resident_target_headroom,
            effective_physical_headroom = ?effective_physical_headroom,
            effective_commit_headroom = ?effective_commit_headroom,
            limiting_factor,
            request = ?request,
            current = ?current,
            limits = ?limits,
            caller = %caller,
            "Evidence resource admission is busy"
        );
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
    pub profile: ResourceProfile,
    pub resident_target_headroom: u64,
    pub physical_headroom: u64,
    pub commit_headroom: u64,
    pub usage: [u64; 2],
}

impl HostObservation {
    pub(in crate::resource_budget) fn growth(self) -> [u64; 2] {
        [
            self.resident_target_headroom.min(self.physical_headroom),
            self.commit_headroom,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::resource_budget) struct HostChargeSnapshot {
    pub sample_present: bool,
    pub profile: Option<ResourceProfile>,
    pub resident_target_headroom: Option<u64>,
    pub physical_headroom: Option<u64>,
    pub commit_headroom: Option<u64>,
    pub pending: [u64; 2],
    pub effective_resident_target_headroom: Option<u64>,
    pub effective_physical_headroom: Option<u64>,
    pub effective_commit_headroom: Option<u64>,
}

pub(in crate::resource_budget) fn limiting_factor(
    current: Resources,
    proposed: Resources,
    static_limits: Resources,
    limits: Resources,
    host_diag: Option<HostChargeSnapshot>,
    active: bool,
) -> &'static str {
    if !active {
        return "parent_inactive";
    }
    if proposed.bytes > limits.bytes.max(current.bytes) {
        let Some(diag) = host_diag else {
            return "static_bytes";
        };
        if !diag.sample_present {
            return "stale_or_missing_host_snapshot";
        }
        if proposed.bytes > static_limits.bytes.max(current.bytes) {
            return "static_bytes";
        }
        let target = diag.effective_resident_target_headroom.unwrap_or(u64::MAX);
        let physical = diag.effective_physical_headroom.unwrap_or(u64::MAX);
        let commit = diag.effective_commit_headroom.unwrap_or(u64::MAX);
        let min_axis = target.min(physical).min(commit);
        return if min_axis == target {
            "resident_target"
        } else if min_axis == physical {
            "physical"
        } else {
            "commit"
        };
    }
    if proposed.metadata > limits.metadata.max(current.metadata) {
        return "metadata";
    }
    if !proposed.fits_growth(current, limits) {
        return "other_resource";
    }
    "none"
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
    pub fn remaining_with_diag(
        &mut self,
        sample: Option<HostObservation>,
        current: u64,
    ) -> (u64, HostChargeSnapshot) {
        let Some(sample) = sample else {
            return (
                0,
                HostChargeSnapshot {
                    sample_present: false,
                    profile: None,
                    resident_target_headroom: None,
                    physical_headroom: None,
                    commit_headroom: None,
                    pending: self.pending,
                    effective_resident_target_headroom: None,
                    effective_physical_headroom: None,
                    effective_commit_headroom: None,
                },
            );
        };
        match self.last {
            Some(last) if sample.at < last.at => {
                return (
                    0,
                    HostChargeSnapshot {
                        sample_present: false,
                        profile: Some(sample.profile),
                        resident_target_headroom: Some(sample.resident_target_headroom),
                        physical_headroom: Some(sample.physical_headroom),
                        commit_headroom: Some(sample.commit_headroom),
                        pending: self.pending,
                        effective_resident_target_headroom: None,
                        effective_physical_headroom: None,
                        effective_commit_headroom: None,
                    },
                );
            }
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
        let effective_target = sample
            .resident_target_headroom
            .saturating_sub(self.pending[0]);
        let effective_physical = sample.physical_headroom.saturating_sub(self.pending[0]);
        let effective_commit = sample.commit_headroom.saturating_sub(self.pending[1]);
        let bypass_target = super::super::scope::resident_target_bypassed();
        let remaining = if bypass_target {
            effective_physical.min(effective_commit)
        } else {
            sample.growth()[0]
                .saturating_sub(self.pending[0])
                .min(effective_commit)
        };
        (
            remaining,
            HostChargeSnapshot {
                sample_present: true,
                profile: Some(sample.profile),
                resident_target_headroom: Some(sample.resident_target_headroom),
                physical_headroom: Some(sample.physical_headroom),
                commit_headroom: Some(sample.commit_headroom),
                pending: self.pending,
                effective_resident_target_headroom: (!bypass_target).then_some(effective_target),
                effective_physical_headroom: Some(effective_physical),
                effective_commit_headroom: Some(effective_commit),
            },
        )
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
