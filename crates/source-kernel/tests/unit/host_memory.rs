use super::*;

fn sample(now: Instant) -> HostMemorySnapshot {
    HostMemorySnapshot {
        total_physical_bytes: Some(32 * 1024 * MIB),
        available_physical_bytes: Some(12 * 1024 * MIB),
        available_commit_bytes: Some(16 * 1024 * MIB),
        resident_bytes: Some(256 * MIB),
        private_bytes: Some(300 * MIB),
        captured_at: now,
    }
}
fn policy(profile: ResourceProfile) -> ProcessResourcePolicy {
    let mut selection = super::super::profile::ProfileSelection::default();
    selection.select(profile, true).unwrap()
}

#[test]
fn unavailable_zero_stale_or_future_samples_pause_growth() {
    let now = Instant::now();
    let policy = policy(ResourceProfile::Standard);
    let mut missing = sample(now);
    missing.available_commit_bytes = None;
    assert_eq!(missing.growth_bytes(policy, 0, now), 0);
    missing.available_commit_bytes = Some(0);
    assert_eq!(missing.growth_bytes(policy, 0, now), 0);
    assert_eq!(
        sample(now).growth_bytes(policy, 0, now + Duration::from_secs(1)),
        0
    );
    assert_eq!(
        sample(now + Duration::from_secs(1)).growth_bytes(policy, 0, now),
        0
    );
}

#[test]
fn resampling_and_rss_decline_do_not_erase_live_commitments() {
    let now = Instant::now();
    let policy = policy(ResourceProfile::Workstation);
    let first = sample(now);
    let outstanding = first.growth_bytes(policy, 0, now);
    assert_eq!(first.growth_bytes(policy, outstanding, now), 0);
    let mut next = sample(now + Duration::from_millis(100));
    next.resident_bytes = Some(128 * MIB);
    // Only the measured 128 MiB extra headroom becomes available, never a fresh full allowance.
    assert_eq!(
        next.growth_bytes(policy, outstanding, next.captured_at),
        128 * MIB
    );
    assert_eq!(
        next.growth_bytes(policy, outstanding + 128 * MIB, next.captured_at),
        0
    );
}

#[test]
fn standard_e01_parse_then_floor_and_reader_have_minimum_progress_space() {
    let now = Instant::now();
    let policy = policy(ResourceProfile::Standard);
    let first = sample(now);
    assert!(first.growth_bytes(policy, 0, now) >= 1024 * MIB);
    // Parse shrinks to metadata before the retained 1020 MiB workspace floor is taken.
    assert!(first.growth_bytes(policy, 258 * MIB, now) >= 1020 * MIB);
    // A small retained plan plus the floor still leaves a reader-sized incremental slot.
    assert!(first.growth_bytes(policy, 1020 * MIB + 64 * MIB, now) >= 192 * MIB);
}

#[test]
fn workstation_honors_raw_physical_and_commit_reserve_once() {
    let now = Instant::now();
    let policy = policy(ResourceProfile::Workstation);
    let mut sample = sample(now);
    sample.available_physical_bytes = Some(2 * 1024 * MIB);
    sample.available_commit_bytes = Some(3 * 1024 * MIB);
    assert_eq!(sample.growth_bytes(policy, 0, now), 1024 * MIB);
    sample.available_commit_bytes = Some(1024 * MIB + 1);
    assert_eq!(sample.growth_bytes(policy, 0, now), 1);
}

// Pending owner-aware policy, deliberately not active in the production floor-based pool.
trait IncrementalPolicy {
    fn growth_bytes(&self, policy: ProcessResourcePolicy, outstanding: u64, now: Instant) -> u64;
}
impl IncrementalPolicy for HostMemorySnapshot {
    fn growth_bytes(&self, policy: ProcessResourcePolicy, outstanding: u64, now: Instant) -> u64 {
        if !self.valid_at(now) {
            return 0;
        }
        let reserve = physical_reserve(policy.profile, self.total_physical_bytes.unwrap_or(0));
        let commit_reserve = if policy.profile == ResourceProfile::Workstation {
            1024 * MIB
        } else {
            reserve
        };
        policy
            .resident_target_bytes
            .saturating_sub(self.resident_bytes.unwrap_or(0))
            .saturating_sub(256 * MIB)
            .min(
                self.available_physical_bytes
                    .unwrap_or(0)
                    .saturating_sub(reserve),
            )
            .min(
                self.available_commit_bytes
                    .unwrap_or(0)
                    .saturating_sub(commit_reserve),
            )
            .saturating_sub(outstanding)
    }
}

#[test]
fn current_standard_capacity_keeps_existing_physical_plus_rss_semantics() {
    let now = Instant::now();
    let mut sample = sample(now);
    sample.resident_bytes = Some(1536 * MIB);
    assert!(sample.admission_capacity(policy(ResourceProfile::Standard), now) >= 1536 * MIB);
    sample.available_commit_bytes = None;
    assert_eq!(
        sample.admission_capacity(policy(ResourceProfile::Standard), now),
        0
    );
}
