use super::*;
use std::sync::atomic::AtomicU64;

fn dynamic_pool(capacity: Arc<AtomicU64>) -> ResourcePool {
    let mut pool = ResourcePool::new(Resources {
        bytes: 100,
        cpu: 2,
        ..Default::default()
    });
    let at = std::time::Instant::now();
    Arc::get_mut(&mut pool.0).unwrap().host_headroom = Some(Arc::new(move || {
        let g = capacity.load(Ordering::Acquire);
        Some(host::HostObservation {
            at,
            profile: ResourceProfile::Standard,
            resident_target_headroom: g,
            physical_headroom: g,
            commit_headroom: g,
            usage: [0; 2],
        })
    }));
    pool
}

#[test]
fn shrink_drop_and_retirement_notify_shared_tree_version_after_accounting() {
    let root = ResourcePool::new(Resources {
        bytes: 100,
        ..Default::default()
    });
    let workspace = root.bounded_scope(root.limits(), None).unwrap();
    let child = workspace.pool();
    let changes = root.changes();
    let before = changes.version();
    let permit = child
        .try_acquire(
            Resources {
                bytes: 60,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let permit = permit
        .shrink(Resources {
            bytes: 20,
            ..Default::default()
        })
        .unwrap();
    assert_ne!(changes.version(), before);
    assert_eq!(root.snapshot().0.bytes, 20);
    let before = changes.version();
    drop(workspace);
    assert_ne!(changes.version(), before);
    assert_eq!(root.snapshot().0.bytes, 20);
    drop(permit);
    assert_eq!(root.snapshot().0, Resources::default());
    assert_eq!(child.snapshot().0, Resources::default());
}

#[test]
fn nested_scope_recovers_capacity_and_preserves_explicit_static_limit() {
    let capacity = Arc::new(AtomicU64::new(40));
    let root = dynamic_pool(capacity.clone());
    let workspace = root
        .bounded_scope(
            Resources {
                bytes: 80,
                cpu: 2,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let nested = workspace
        .pool()
        .bounded_scope(
            Resources {
                bytes: 70,
                cpu: 2,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let first = nested
        .pool()
        .try_acquire(
            Resources {
                bytes: 30,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    capacity.store(10, Ordering::Release);
    assert!(matches!(
        nested.pool().try_acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None
        ),
        Err(ResourceError::Busy)
    ));
    assert_eq!(root.snapshot().0.bytes, 30);
    capacity.store(100, Ordering::Release);
    let second = nested
        .pool()
        .try_acquire(
            Resources {
                bytes: 40,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, 70);
    assert!(matches!(
        nested.pool().try_acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None
        ),
        Err(ResourceError::Busy)
    ));
    drop((first, second, nested, workspace));
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn sibling_competition_serializes_shared_ancestor_accounting() {
    let root = ResourcePool::new(Resources {
        bytes: 100,
        ..Default::default()
    });
    let children: Vec<_> = (0..8)
        .map(|_| root.bounded_scope(root.limits(), None).unwrap())
        .collect();
    let barrier = Arc::new(std::sync::Barrier::new(8));
    let handles: Vec<_> = children
        .iter()
        .map(|child| {
            let pool = child.pool();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                pool.try_acquire(
                    Resources {
                        bytes: 60,
                        ..Default::default()
                    },
                    None,
                )
            })
        })
        .collect();
    let permits: Vec<_> = handles
        .into_iter()
        .filter_map(|handle| handle.join().unwrap().ok())
        .collect();
    assert_eq!(permits.len(), 1);
    assert_eq!(root.snapshot().0.bytes, 60);
    assert_eq!(root.snapshot().1.bytes, 60);
    drop((permits, children));
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn notification_captured_before_predicate_does_not_lose_prior_wakeup() {
    let change = ResourceChange::default();
    let observed = change.version();
    change.notify();
    assert_ne!(
        change.wait_for_change(observed, Duration::from_secs(1)),
        observed
    );
}

#[test]
fn top_level_pressure_wait_without_owned_progress_resources_resumes_on_recovery() {
    let capacity = Arc::new(AtomicU64::new(0));
    let root = dynamic_pool(capacity.clone());
    let thread_root = root.clone();
    let (ready, waiting) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        ready.send(()).unwrap();
        thread_root
            .acquire_blocking(
                Resources {
                    bytes: 60,
                    ..Default::default()
                },
                &AtomicBool::new(false),
            )
            .unwrap()
    });
    waiting.recv_timeout(Duration::from_secs(1)).unwrap();
    capacity.store(100, Ordering::Release);
    root.changes().notify();
    let permit = worker.join().unwrap();
    assert_eq!(root.snapshot().0.bytes, 60);
    drop(permit);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn simultaneous_same_sample_acquires_share_one_incremental_allowance() {
    let capacity = Arc::new(AtomicU64::new(100));
    let root = dynamic_pool(capacity);
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let root = root.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                root.try_acquire(
                    Resources {
                        bytes: 60,
                        ..Default::default()
                    },
                    None,
                )
            })
        })
        .collect();
    let permits: Vec<_> = handles
        .into_iter()
        .filter_map(|worker| worker.join().unwrap().ok())
        .collect();
    assert_eq!(permits.len(), 1);
    assert_eq!(root.snapshot().0.bytes, 60);
    drop(permits);
    assert_eq!(root.snapshot().0.bytes, 0);
}

#[test]
fn invalid_telemetry_keeps_grants_allows_cpu_and_release_then_recovers() {
    let capacity = Arc::new(AtomicU64::new(100));
    let root = dynamic_pool(capacity.clone());
    let permit = root
        .try_acquire(
            Resources {
                bytes: 60,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    capacity.store(0, Ordering::Release);
    assert!(matches!(
        root.try_acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None
        ),
        Err(ResourceError::Busy)
    ));
    let cpu = root
        .try_acquire(
            Resources {
                cpu: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, 60);
    drop((permit, cpu));
    assert_eq!(root.snapshot().0, Resources::default());
    capacity.store(100, Ordering::Release);
    let permit = root
        .try_acquire(
            Resources {
                bytes: 100,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    drop(permit);
    assert_eq!(root.snapshot().0, Resources::default());
}
