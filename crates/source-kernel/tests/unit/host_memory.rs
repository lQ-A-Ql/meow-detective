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

#[test]
fn workstation_metadata_does_not_scale_with_the_root_byte_limit() {
    let workstation = policy(ResourceProfile::Workstation);
    let standard = policy(ResourceProfile::Standard);
    assert!(workstation.root_bytes > standard.root_bytes);
    assert_eq!(workstation.metadata_limit_bytes(), standard.root_bytes);
    assert_eq!(standard.metadata_limit_bytes(), standard.root_bytes);
}

trait IncrementalPolicy {
    fn growth_bytes(&self, policy: ProcessResourcePolicy, outstanding: u64, now: Instant) -> u64;
}
impl IncrementalPolicy for HostMemorySnapshot {
    fn growth_bytes(&self, policy: ProcessResourcePolicy, outstanding: u64, now: Instant) -> u64 {
        self.observed_growth_bytes(policy, now)
            .saturating_sub(outstanding)
    }
}

#[test]
fn root_growth_is_shared_and_live_grants_survive_resampling() {
    use super::super::{ResourceError, ResourcePool, Resources};
    use std::sync::{
        atomic::{AtomicU64, Ordering},
        Barrier,
    };

    let bytes = |bytes| Resources {
        bytes,
        ..Resources::default()
    };
    let mut root = ResourcePool::new(bytes(128));
    let observed = Arc::new(AtomicU64::new(64));
    let headroom = observed.clone();
    Arc::get_mut(&mut root.0).unwrap().host_headroom =
        Some(Arc::new(move || headroom.load(Ordering::Acquire)));
    let first = root.bounded_scope(bytes(128), None).unwrap();
    let second = root.bounded_scope(bytes(128), None).unwrap();
    let barrier = Barrier::new(2);
    let grants = std::thread::scope(|scope| {
        let spawn = |pool: ResourcePool| {
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                pool.acquire(bytes(48), None)
            })
        };
        let a = spawn(first.pool());
        let b = spawn(second.pool());
        [a.join().unwrap(), b.join().unwrap()]
    });
    assert_eq!(grants.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(root.snapshot().0.bytes, 48);
    observed.store(72, Ordering::Release);
    assert_eq!(first.pool().available().bytes, 24);
    assert_eq!(second.pool().available().bytes, 24);
    assert!(matches!(
        root.acquire(bytes(25), None),
        Err(ResourceError::Busy)
    ));
    let extra = root.acquire(bytes(24), None).unwrap();
    observed.store(0, Ordering::Release);
    assert!(matches!(
        root.acquire(bytes(1), None),
        Err(ResourceError::Busy)
    ));
    assert_eq!(root.snapshot().0.bytes, 72);
    drop(extra);
    drop(grants);
    assert_eq!(root.snapshot().0.bytes, 0);
    observed.store(64, Ordering::Release);
    assert!(root.acquire(bytes(64), None).is_ok());
}

#[test]
fn floor_operations_and_new_workspaces_share_the_same_dynamic_headroom() {
    use super::super::{ResourceError, ResourcePool, Resources};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    let bytes = |bytes| Resources {
        bytes,
        ..Resources::default()
    };
    let mut root = ResourcePool::new(bytes(128));
    let headroom = Arc::new(AtomicU64::new(64));
    let sample = headroom.clone();
    Arc::get_mut(&mut root.0).unwrap().host_headroom =
        Some(Arc::new(move || sample.load(Ordering::Acquire)));
    let cancel = AtomicBool::new(false);
    let floor = root.try_workspace(bytes(64), &cancel).unwrap();
    headroom.store(0, Ordering::Release);
    assert!(matches!(
        root.try_workspace(bytes(1), &cancel),
        Err(ResourceError::Busy)
    ));
    assert_eq!(root.available().bytes, 0);
    assert_eq!(floor.pool().available().bytes, 64);
    let covered = floor.pool().allocation_unit(bytes(64), &cancel).unwrap();
    assert_eq!(root.snapshot().0.bytes, 64);
    assert!(matches!(
        floor.pool().allocation_unit(bytes(1), &cancel),
        Err(ResourceError::Busy)
    ));
    drop(floor);
    assert_eq!(root.snapshot().0.bytes, 64);
    drop(covered);
    assert_eq!(root.snapshot().0.bytes, 0);
}

#[test]
fn ordinary_and_workspace_admission_do_not_add_rss_back_to_host_headroom() {
    use super::super::{ResourceError, ResourcePool, Resources};
    use std::sync::atomic::AtomicBool;
    let now = Instant::now();
    let mut sample = sample(now);
    let policy = policy(ResourceProfile::Standard);
    sample.resident_bytes = Some(640 * MIB);
    sample.available_physical_bytes =
        Some(physical_reserve(policy.profile, sample.total_physical_bytes.unwrap()) + 128 * MIB);
    let bytes = |bytes| Resources {
        bytes,
        ..Default::default()
    };
    let mut root = ResourcePool::new(bytes(policy.root_bytes));
    Arc::get_mut(&mut root.0).unwrap().host_headroom =
        Some(Arc::new(move || sample.observed_growth_bytes(policy, now)));
    assert_eq!(root.available().bytes, 128 * MIB);
    assert!(!root.take_reclaim_request());
    assert!(matches!(
        root.acquire(bytes(129 * MIB), None),
        Err(ResourceError::Busy)
    ));
    assert!(root.take_reclaim_request());
    assert!(!root.take_reclaim_request());
    assert!(matches!(
        root.try_workspace(bytes(129 * MIB), &AtomicBool::new(false)),
        Err(ResourceError::Busy)
    ));
    let first = root.acquire(bytes(64 * MIB), None).unwrap();
    let second = root
        .workspace_for(bytes(64 * MIB), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(root.available().bytes, 0);
    let nested = root.bounded_scope(root.static_limits(), None).unwrap();
    assert!(matches!(
        nested.pool().acquire(bytes(1), None),
        Err(ResourceError::Busy)
    ));
    assert!(root.take_reclaim_request());
    drop((first, second));
    assert_eq!(root.available().bytes, 128 * MIB);
}
