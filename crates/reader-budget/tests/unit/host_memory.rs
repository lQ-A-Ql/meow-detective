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
fn standard_e01_parse_and_incremental_reader_have_progress_space() {
    let now = Instant::now();
    let policy = policy(ResourceProfile::Standard);
    let first = sample(now);
    assert!(first.growth_bytes(policy, 0, now) >= 1024 * MIB);
    // A retained metadata plan does not lock a catalog-wide workspace.
    assert!(first.growth_bytes(policy, 258 * MIB, now) >= 192 * MIB);
    // Held bytes near the process ceiling still leave room for a reader.
    assert!(first.growth_bytes(policy, 1084 * MIB, now) >= 192 * MIB);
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

#[test]
fn workstation_admits_2000_mib_after_3000_mib_becomes_resident() {
    use super::super::{ResourcePool, Resources};

    let now = Instant::now();
    let mut initial = sample(now - Duration::from_millis(100));
    initial.resident_bytes = Some(200 * MIB);
    initial.private_bytes = Some(250 * MIB);
    let live = Arc::new(Mutex::new(initial));
    let policy = policy(ResourceProfile::Workstation);
    let bytes = |n| Resources {
        bytes: n * MIB,
        ..Resources::default()
    };
    let mut root = ResourcePool::new(bytes(6144));
    let source = live.clone();
    Arc::get_mut(&mut root.0).unwrap().host_headroom = Some(Arc::new(move || {
        source.lock().unwrap().observation(policy, now)
    }));
    let _existing = root.try_acquire(bytes(3000), None).unwrap();
    let mut measured = sample(now);
    measured.resident_bytes = Some(3200 * MIB);
    measured.private_bytes = Some(3250 * MIB);
    *live.lock().unwrap() = measured;
    assert_eq!(root.available().bytes, 2688 * MIB);
    assert!(root.try_acquire(bytes(2000), None).is_ok());
}

#[test]
fn refresh_without_usage_growth_keeps_lazy_grants_and_commit_is_independent() {
    use super::super::{ResourceError, ResourcePool, Resources};
    let now = Instant::now();
    let live = Arc::new(Mutex::new(Some(HostObservation {
        at: now,
        profile: ResourceProfile::Standard,
        resident_target_headroom: 100,
        physical_headroom: 100,
        commit_headroom: 100,
        usage: [20, 20],
    })));
    let bytes = |bytes| Resources {
        bytes,
        ..Resources::default()
    };
    let mut root = ResourcePool::new(bytes(300));
    let source = live.clone();
    Arc::get_mut(&mut root.0).unwrap().host_headroom =
        Some(Arc::new(move || *source.lock().unwrap()));
    let workspace = root.bounded_scope(bytes(300), None).unwrap();
    let pool = workspace.pool();
    let existing = pool.try_acquire(bytes(80), None).unwrap();
    let advance = |millis, growth: [u64; 2], usage| {
        *live.lock().unwrap() = Some(HostObservation {
            at: now + Duration::from_millis(millis),
            profile: ResourceProfile::Standard,
            resident_target_headroom: growth[0],
            physical_headroom: growth[0],
            commit_headroom: growth[1],
            usage,
        });
    };
    advance(100, [100, 100], [20, 20]);
    assert_eq!(pool.available().bytes, 20);
    advance(200, [120, 100], [100, 20]);
    // Physical visibility is not proof that system commit has been charged.
    assert_eq!(pool.available().bytes, 20);
    assert!(matches!(
        pool.try_acquire(bytes(21), None),
        Err(ResourceError::Busy)
    ));
    advance(300, [120, 60], [100, 100]);
    assert_eq!(root.available().bytes, 60);
    let temporary = pool.try_acquire(bytes(40), None).unwrap();
    assert_eq!(root.available().bytes, 20);
    advance(400, [120, 60], [100, 100]);
    assert_eq!(root.available().bytes, 20);
    drop(temporary);
    assert_eq!(root.available().bytes, 60);
    let remaining = root.try_acquire(bytes(40), None).unwrap();
    advance(500, [80, 20], [140, 140]);
    assert_eq!(root.available().bytes, 20);
    // The nested parent's previously observed bytes disappear when it closes.
    // That fall must not turn the unrelated root holder back into a debit.
    drop(existing);
    advance(600, [160, 100], [60, 60]);
    assert_eq!(root.available().bytes, 100);
    *live.lock().unwrap() = None;
    assert_eq!(root.available().bytes, 0);
    assert!(matches!(
        root.try_acquire(bytes(1), None),
        Err(ResourceError::Busy)
    ));
    drop(remaining);
    assert_eq!(root.snapshot().0.bytes, 0);
}

#[test]
fn standard_profile_resident_grants_leave_room_under_its_static_limit() {
    use super::super::{ResourcePool, Resources};
    let now = Instant::now();
    let mut initial = sample(now - Duration::from_millis(100));
    initial.resident_bytes = Some(50 * MIB);
    initial.private_bytes = Some(100 * MIB);
    let live = Arc::new(Mutex::new(initial));
    let policy = policy(ResourceProfile::Standard);
    let bytes = |n| Resources {
        bytes: n * MIB,
        ..Resources::default()
    };
    let mut root = ResourcePool::new(Resources {
        bytes: policy.root_bytes,
        ..Resources::default()
    });
    let source = live.clone();
    Arc::get_mut(&mut root.0).unwrap().host_headroom = Some(Arc::new(move || {
        source.lock().unwrap().observation(policy, now)
    }));
    let _held = root.try_acquire(bytes(900), None).unwrap();
    let mut measured = sample(now);
    measured.resident_bytes = Some(950 * MIB);
    measured.private_bytes = Some(1000 * MIB);
    *live.lock().unwrap() = measured;
    assert_eq!(root.available().bytes, policy.root_bytes - 900 * MIB);
    assert!(root.try_acquire(bytes(600), None).is_ok());
}

trait IncrementalPolicy {
    fn growth_bytes(&self, policy: ProcessResourcePolicy, outstanding: u64, now: Instant) -> u64;
}
impl IncrementalPolicy for HostMemorySnapshot {
    fn growth_bytes(&self, policy: ProcessResourcePolicy, outstanding: u64, now: Instant) -> u64 {
        self.observation(policy, now).map_or(0, |sample| {
            let growth = sample.growth();
            growth[0].min(growth[1]).saturating_sub(outstanding)
        })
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
    let at = Instant::now();
    Arc::get_mut(&mut root.0).unwrap().host_headroom = Some(Arc::new(move || {
        let g = headroom.load(Ordering::Acquire);
        Some(HostObservation {
            at,
            profile: ResourceProfile::Standard,
            resident_target_headroom: g,
            physical_headroom: g,
            commit_headroom: g,
            usage: [0; 2],
        })
    }));
    let first = root.bounded_scope(bytes(128), None).unwrap();
    let second = root.bounded_scope(bytes(128), None).unwrap();
    let barrier = Barrier::new(2);
    let grants = std::thread::scope(|scope| {
        let spawn = |pool: ResourcePool| {
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                pool.try_acquire(bytes(48), None)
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
        root.try_acquire(bytes(25), None),
        Err(ResourceError::Busy)
    ));
    let extra = root.try_acquire(bytes(24), None).unwrap();
    observed.store(0, Ordering::Release);
    assert!(matches!(
        root.try_acquire(bytes(1), None),
        Err(ResourceError::Busy)
    ));
    assert_eq!(root.snapshot().0.bytes, 72);
    drop(extra);
    drop(grants);
    assert_eq!(root.snapshot().0.bytes, 0);
    observed.store(64, Ordering::Release);
    assert!(root.try_acquire(bytes(64), None).is_ok());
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
    let at = Instant::now();
    Arc::get_mut(&mut root.0).unwrap().host_headroom = Some(Arc::new(move || {
        let g = sample.load(Ordering::Acquire);
        Some(HostObservation {
            at,
            profile: ResourceProfile::Standard,
            resident_target_headroom: g,
            physical_headroom: g,
            commit_headroom: g,
            usage: [0; 2],
        })
    }));
    let cancel = AtomicBool::new(false);
    let floor = root.try_workspace(bytes(64), &cancel).unwrap();
    headroom.store(0, Ordering::Release);
    assert!(matches!(
        root.try_workspace(bytes(1), &cancel),
        Err(ResourceError::Busy)
    ));
    assert_eq!(root.available().bytes, 0);
    assert_eq!(floor.pool().available().bytes, 64);
    let covered = floor.pool().try_acquire(bytes(64), Some(&cancel)).unwrap();
    assert_eq!(root.snapshot().0.bytes, 64);
    assert!(matches!(
        floor.pool().try_acquire(bytes(1), Some(&cancel)),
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
        Some(Arc::new(move || sample.observation(policy, now)));
    assert_eq!(root.available().bytes, 128 * MIB);
    assert!(!root.take_reclaim_request());
    assert!(matches!(
        root.try_acquire(bytes(129 * MIB), None),
        Err(ResourceError::Busy)
    ));
    assert!(root.take_reclaim_request());
    assert!(!root.take_reclaim_request());
    assert!(matches!(
        root.try_workspace(bytes(129 * MIB), &AtomicBool::new(false)),
        Err(ResourceError::Busy)
    ));
    let first = root.try_acquire(bytes(64 * MIB), None).unwrap();
    let second = root
        .workspace_for(bytes(64 * MIB), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(root.available().bytes, 0);
    let nested = root.bounded_scope(root.static_limits(), None).unwrap();
    assert!(matches!(
        nested.pool().try_acquire(bytes(1), None),
        Err(ResourceError::Busy)
    ));
    assert!(root.take_reclaim_request());
    drop((first, second));
    assert_eq!(root.available().bytes, 128 * MIB);
}

#[test]
fn host_observation_and_diagnostics_distinguish_raw_axes_and_pending_deduction() {
    use super::super::{ResourcePool, Resources};

    let now = Instant::now();
    let policy = policy(ResourceProfile::Workstation);
    let mut snap = sample(now);
    snap.resident_bytes = Some(policy.resident_target_bytes - 456 * MIB);
    snap.available_physical_bytes = Some(1024 * MIB + 512 * MIB);
    snap.available_commit_bytes = Some(1024 * MIB + 100 * MIB);
    let obs = snap.observation(policy, now).unwrap();
    assert_eq!(obs.profile, ResourceProfile::Workstation);
    assert_eq!(obs.resident_target_headroom, 200 * MIB);
    assert_eq!(obs.physical_headroom, 512 * MIB);
    assert_eq!(obs.commit_headroom, 100 * MIB);

    let mut charges = ledger::HostCharges::default();
    let (remaining, diag) = charges.remaining_with_diag(Some(obs), 80 * MIB);
    assert_eq!(remaining, 20 * MIB);
    assert_eq!(diag.pending, [80 * MIB, 80 * MIB]);
    assert_eq!(diag.effective_resident_target_headroom, Some(120 * MIB));
    assert_eq!(diag.effective_physical_headroom, Some(432 * MIB));
    assert_eq!(diag.effective_commit_headroom, Some(20 * MIB));
    let current = Resources {
        bytes: 80 * MIB,
        ..Default::default()
    };
    let proposed = Resources {
        bytes: 120 * MIB,
        ..Default::default()
    };
    let static_limits = Resources {
        bytes: 4096 * MIB,
        ..Default::default()
    };
    let effective = Resources {
        bytes: 100 * MIB,
        ..Default::default()
    };
    assert_eq!(
        ledger::limiting_factor(
            current,
            proposed,
            static_limits,
            effective,
            Some(diag),
            true
        ),
        "commit"
    );
    assert_eq!(
        ledger::limiting_factor(
            current,
            Resources {
                bytes: 5000 * MIB,
                ..Default::default()
            },
            static_limits,
            effective,
            Some(diag),
            true
        ),
        "static_bytes"
    );
    assert_eq!(
        ledger::limiting_factor(current, proposed, static_limits, effective, None, true),
        "static_bytes"
    );
    assert_eq!(
        ledger::limiting_factor(
            current,
            proposed,
            static_limits,
            effective,
            Some(diag),
            false
        ),
        "parent_inactive"
    );

    let root = ResourcePool::new(static_limits);
    let child = root.bounded_scope(static_limits, None).unwrap();
    assert!(root.0.parent.is_none());
    assert!(child.pool().0.parent.is_some());
}

#[test]
fn child_pool_rejection_logs_root_host_diagnostics_and_external_caller() {
    use super::super::{ResourceError, ResourcePool, Resources};

    let now = Instant::now();
    let policy = policy(ResourceProfile::Workstation);
    let mut snap = sample(now);
    snap.resident_bytes = Some(policy.resident_target_bytes - 456 * MIB);
    snap.available_physical_bytes = Some(1024 * MIB + 512 * MIB);
    snap.available_commit_bytes = Some(1024 * MIB + 100 * MIB);
    let obs = snap.observation(policy, now).unwrap();

    let mut root = ResourcePool::new(Resources {
        bytes: 4096 * MIB,
        ..Default::default()
    });
    Arc::get_mut(&mut root.0).unwrap().host_headroom = Some(Arc::new(move || Some(obs)));
    let _held = root
        .try_acquire(
            Resources {
                bytes: 80 * MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let child = root.bounded_scope(root.static_limits(), None).unwrap();
    let events = Arc::new(Mutex::new(Vec::<String>::new()));
    let subscriber = DebugCapture(events.clone());
    let err = tracing::subscriber::with_default(subscriber, || {
        child.pool().try_acquire(
            Resources {
                bytes: 40 * MIB,
                ..Default::default()
            },
            None,
        )
    });
    assert!(matches!(err, Err(ResourceError::Busy)));
    let recorded = events.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    let line = &recorded[0];
    assert!(line.contains("has_parent=false"), "{line}");
    assert!(line.contains("limiting_factor=\"commit\""), "{line}");
    assert!(line.contains("pending_physical="), "{line}");
    assert!(line.contains("pending_commit="), "{line}");
    assert!(line.contains("commit_headroom=Some("), "{line}");
    assert!(line.contains("effective_commit_headroom=Some("), "{line}");
    assert!(line.contains("host_memory.rs"), "{line}");
    assert!(!line.contains("resource_budget.rs"), "{line}");
    assert!(!line.contains("hierarchy.rs"), "{line}");
}

#[test]
fn resident_target_bypass_ignores_soft_target_only_and_blocking_waits_expire() {
    use super::super::{bypass_resident_target, ResourceError, ResourcePool, Resources};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    let bytes = |n| Resources {
        bytes: n * MIB,
        ..Default::default()
    };
    let policy = policy(ResourceProfile::Standard);
    let phys_avail = Arc::new(AtomicU64::new(12 * 1024 * MIB));
    let commit_avail = Arc::new(AtomicU64::new(16 * 1024 * MIB));
    let phys = Arc::clone(&phys_avail);
    let commit = Arc::clone(&commit_avail);
    let root = ResourcePool::with_host_headroom(
        bytes(2048),
        policy,
        Arc::new(move || HostMemorySnapshot {
            total_physical_bytes: Some(32 * 1024 * MIB),
            available_physical_bytes: Some(phys.load(Ordering::Acquire)),
            available_commit_bytes: Some(commit.load(Ordering::Acquire)),
            resident_bytes: Some(policy.resident_target_bytes.saturating_sub(100 * MIB)),
            private_bytes: Some(policy.resident_target_bytes.saturating_sub(100 * MIB)),
            captured_at: Instant::now(),
        }),
    );

    assert!(matches!(
        root.try_acquire(bytes(40), None),
        Err(ResourceError::Busy)
    ));
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        root.acquire_blocking_timeout(bytes(40), &cancel, Duration::from_millis(25)),
        Err(ResourceError::DeadlineExceeded)
    ));
    assert!(matches!(
        root.workspace_for_timeout(bytes(40), &cancel, Duration::from_millis(25)),
        Err(ResourceError::DeadlineExceeded)
    ));

    {
        let _bypass = bypass_resident_target();
        let permit = root.try_acquire(bytes(40), None).unwrap();
        drop(permit);

        phys_avail.store(128 * MIB, Ordering::Release);
        assert!(matches!(
            root.try_acquire(bytes(40), None),
            Err(ResourceError::Busy)
        ));
        phys_avail.store(12 * 1024 * MIB, Ordering::Release);
        commit_avail.store(128 * MIB, Ordering::Release);
        assert!(matches!(
            root.try_acquire(bytes(40), None),
            Err(ResourceError::Busy)
        ));
    }
    assert!(matches!(
        root.try_acquire(bytes(40), None),
        Err(ResourceError::Busy)
    ));
}

struct DebugCapture(Arc<Mutex<Vec<String>>>);

impl tracing::Subscriber for DebugCapture {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::DEBUG
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        struct Formatter(String);
        impl tracing::field::Visit for Formatter {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.push_str(&format!("{}={value:?} ", field.name()));
            }
        }
        let mut visitor = Formatter(String::new());
        event.record(&mut visitor);
        self.0.lock().unwrap().push(visitor.0);
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}
