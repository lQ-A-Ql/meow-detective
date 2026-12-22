use super::*;

const WORKSPACE_BYTES: u64 = 1020 * MIB;
const TEST_CATALOG_DEMAND: u64 = 180 * MIB;

fn fixture_workspace_request() -> Resources {
    Resources {
        bytes: WORKSPACE_BYTES,
        ..Default::default()
    }
}

#[test]
fn incremental_memory_charge_uses_exact_headroom_and_releases_on_drop() {
    let request = |bytes| Resources {
        bytes,
        ..Default::default()
    };
    let pool = ResourcePool::new(request(64 * 1024));
    let occupied = pool.try_acquire(request(60 * 1024), None).unwrap();
    let mut charge = MemoryCharge::default();
    charge.grow(&pool, 1024).unwrap();
    assert_eq!(charge.used(), 1024);
    assert_eq!(pool.snapshot().0.bytes, 61 * 1024);
    assert!(matches!(
        charge.grow(&pool, 4 * 1024),
        Err(ResourceError::Busy)
    ));
    assert_eq!(charge.used(), 1024);
    drop(occupied);
    charge.grow(&pool, 4 * 1024).unwrap();
    assert!(matches!(
        charge.grow(&pool, 64 * 1024),
        Err(ResourceError::Limit {
            resource: ResourceKind::Bytes,
            ..
        })
    ));
    assert_eq!(charge.used(), 5 * 1024);
    drop(charge);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[path = "elastic_resource_budget.rs"]
mod elastic;

#[path = "resource_budget_notifications.rs"]
mod notifications;

#[path = "resource_owner.rs"]
mod owner;

#[path = "resource_phase_progress.rs"]
mod phases;

#[test]
fn default_cpu_budget_uses_every_available_processor_without_override() {
    if std::env::var_os("FORENSICS_TEST_CPU_CAPACITY").is_some() {
        return;
    }
    let available = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1);
    assert_eq!(default_cpu_budget(), available);
}

#[test]
fn vector_admission_never_overcommits_and_drop_releases_every_dimension() {
    let pool = ResourcePool::new(Resources {
        bytes: 100,
        metadata: 50,
        readers: 2,
        handles: 4,
        workers: 2,
        cpu: 2,
        catalogs: 1,
        io_domains: 1,
    });
    let request = Resources {
        bytes: 60,
        metadata: 30,
        readers: 1,
        handles: 3,
        workers: 1,
        cpu: 1,
        catalogs: 1,
        io_domains: 1,
    };
    let permit = pool.try_acquire(request, None).unwrap();
    assert!(matches!(
        pool.try_acquire(request, None),
        Err(ResourceError::Busy)
    ));
    assert_eq!(pool.snapshot().0, request);
    drop(permit);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert!(pool.snapshot().1.fits(pool.limits()));
}
#[test]
fn parse_reservation_transfers_to_shared_metadata_without_waiting() {
    let pool = ResourcePool::new(Resources {
        bytes: 100,
        metadata: 50,
        ..Default::default()
    });
    let parse = pool
        .try_acquire(
            Resources {
                bytes: 100,
                metadata: 50,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let shared = Arc::new(
        parse
            .shrink(Resources {
                bytes: 30,
                metadata: 30,
                ..Default::default()
            })
            .unwrap(),
    );
    let reader = shared.clone();
    drop(shared);
    assert_eq!(pool.snapshot().0.bytes, 30);
    drop(reader);
    assert_eq!(pool.snapshot().0, Resources::default());
}
#[test]
fn waiting_for_resources_is_cancelled_and_does_not_leak_a_reservation() {
    let pool = ResourcePool::new(Resources {
        bytes: 1,
        ..Default::default()
    });
    let permit = pool
        .try_acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    std::thread::scope(|scope| {
        let thread_cancel = cancel.clone();
        let thread_pool = pool.clone();
        let worker = scope.spawn(move || {
            thread_pool.acquire_blocking(
                Resources {
                    bytes: 1,
                    ..Default::default()
                },
                &thread_cancel,
            )
        });
        std::thread::sleep(Duration::from_millis(20));
        cancel.store(true, Ordering::Release);
        assert!(matches!(
            worker.join().unwrap(),
            Err(ResourceError::Cancelled)
        ));
    });
    drop(permit);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn retired_workspace_keeps_only_borrowed_bytes_charged_until_last_drop() {
    let root = ResourcePool::new(Resources {
        bytes: 1536 * MIB,
        workers: u64::MAX,
        ..Default::default()
    });
    let job = root
        .workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
        .unwrap();
    let child = job.pool();
    let borrowed = child
        .try_acquire(
            Resources {
                bytes: 17 * MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, WORKSPACE_BYTES);
    assert_eq!(child.snapshot().0.bytes, 17 * MIB);
    drop(job);
    assert_eq!(root.snapshot().0.bytes, 17 * MIB);
    assert_eq!(root.snapshot().0.workers, 0);
    assert!(matches!(
        child.try_acquire(Resources::default(), None),
        Err(ResourceError::Busy)
    ));
    drop(borrowed);
    assert_eq!(root.snapshot().0, Resources::default());
}
#[test]
fn nested_phase_cannot_wait_on_resources_it_already_holds() {
    let root = ResourcePool::new(Resources {
        bytes: WORKSPACE_BYTES,
        workers: u64::MAX,
        ..Default::default()
    });
    let job = root
        .workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
        .unwrap();
    let child = job.pool();
    let phase = child
        .try_acquire(
            Resources {
                bytes: 800 * MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert!(matches!(
        child.try_acquire(
            Resources {
                bytes: 300 * MIB,
                ..Default::default()
            },
            Some(&AtomicBool::new(false))
        ),
        Err(ResourceError::Busy)
    ));
    drop(phase);
    drop(job);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn two_maximum_e01_metadata_owners_leave_capacity_for_one_workspace() {
    let root = ResourcePool::new(Resources {
        bytes: 1536 * MIB,
        metadata: 516 * MIB,
        workers: u64::MAX,
        ..Default::default()
    });
    let request = Resources {
        bytes: 258 * MIB,
        metadata: 258 * MIB,
        ..Default::default()
    };
    let first = root.try_acquire(request, None).unwrap();
    let second = root.try_acquire(request, None).unwrap();
    let workspace = root
        .workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, root.limits().bytes);
    drop(workspace);
    drop(first);
    drop(second);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn collection_metadata_and_one_heavy_workspace_share_the_process_budget() {
    let root = ResourcePool::new(Resources {
        bytes: 1536 * MIB,
        metadata: 516 * MIB,
        workers: u64::MAX,
        ..Default::default()
    });
    let plan = root
        .try_acquire(
            Resources {
                bytes: 4 * MIB,
                metadata: 4 * MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let workspace = root
        .workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
        .unwrap();
    assert!(matches!(
        root.try_acquire(
            Resources {
                bytes: WORKSPACE_BYTES,
                ..Default::default()
            },
            None
        ),
        Err(ResourceError::Busy)
    ));
    let verification = workspace
        .pool()
        .try_acquire(
            Resources {
                bytes: 256 * MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let enumeration = workspace
        .pool()
        .try_acquire(
            Resources {
                bytes: TEST_CATALOG_DEMAND,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert!(root.snapshot().1.fits(root.limits()));
    drop(workspace);
    assert_eq!(
        root.snapshot().0.bytes,
        4 * MIB + 256 * MIB + TEST_CATALOG_DEMAND
    );
    drop(verification);
    drop(enumeration);
    drop(plan);
    assert_eq!(root.snapshot().0, Resources::default());
}
