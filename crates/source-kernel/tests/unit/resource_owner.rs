use super::*;

fn limits() -> Resources {
    Resources {
        bytes: 2048 * MIB,
        metadata: 512 * MIB,
        readers: 2,
        handles: 16,
        cpu: 2,
        ..Default::default()
    }
}

#[test]
fn explicit_reader_route_keeps_one_owner_across_threads_and_retirement() {
    use evidence_core::reader::ReaderAdmission;
    let root = ResourcePool::new(limits());
    let owner = root.bounded_scope(root.static_limits(), None).unwrap();
    let pool = owner.pool();
    let metadata = Arc::new(
        pool.acquire(
            Resources {
                bytes: 64,
                metadata: 64,
                ..Default::default()
            },
            None,
        )
        .unwrap(),
    );
    let route = crate::source_runtime::ResourceRoute::for_pool(pool.clone());
    let budget = crate::source_runtime::ReaderBudget {
        bytes: 192,
        handles: 1,
        route: route.clone(),
    };
    let thread_metadata = metadata.clone();
    let reader = std::thread::spawn(move || (budget.acquire().unwrap(), thread_metadata))
        .join()
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, 256);
    assert_eq!(pool.snapshot().0.bytes, 256);
    drop(metadata);
    drop(owner);
    assert_eq!(root.snapshot().0.bytes, 256);
    assert!(!route.scope().unwrap().active());
    drop(reader);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn explicit_e01_plan_owner_does_not_depend_on_reader_thread_tls() {
    let root = ResourcePool::new(limits());
    let owner = root.bounded_scope(root.static_limits(), None).unwrap();
    let pool = owner.pool();
    let route = crate::source_runtime::ResourceRoute::for_pool(pool.clone());
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let plan =
        crate::source_runtime::open_e01_plan(&path, Some(&AtomicBool::new(false)), None, route)
            .unwrap();
    let metadata = plan.metadata_bytes();
    assert_eq!(pool.snapshot().0.bytes, metadata);
    assert_eq!(root.snapshot().0.bytes, metadata);
    let reader = std::thread::spawn(move || plan.open_reader().unwrap())
        .join()
        .unwrap();
    assert!(pool.snapshot().0.bytes > metadata);
    assert_eq!(root.snapshot().0.bytes, pool.snapshot().0.bytes);
    drop(owner);
    assert!(root.snapshot().0.bytes > metadata);
    drop(reader);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn complete_allocation_unit_never_waits_while_its_owner_retains_resources() {
    let root = ResourcePool::new(Resources {
        bytes: 100,
        ..Default::default()
    });
    let owner = root.bounded_scope(root.static_limits(), None).unwrap();
    let pool = owner.pool();
    let held = pool
        .allocation_unit(
            Resources {
                bytes: 60,
                ..Default::default()
            },
            &AtomicBool::new(false),
        )
        .unwrap();
    assert!(matches!(
        pool.allocation_unit(
            Resources {
                bytes: 60,
                ..Default::default()
            },
            &AtomicBool::new(false)
        ),
        Err(ResourceError::Busy)
    ));
    assert_eq!(root.snapshot().0.bytes, 60);
    drop(held);
    let next = pool
        .allocation_unit(
            Resources {
                bytes: 100,
                ..Default::default()
            },
            &AtomicBool::new(false),
        )
        .unwrap();
    drop(next);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn empty_owner_allocation_unit_can_queue_for_sibling_release() {
    let root = ResourcePool::new(Resources {
        bytes: 100,
        ..Default::default()
    });
    let first = root.bounded_scope(root.static_limits(), None).unwrap();
    let second = root.bounded_scope(root.static_limits(), None).unwrap();
    let held = first
        .pool()
        .acquire(
            Resources {
                bytes: 100,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let pool = second.pool();
    let worker = std::thread::spawn(move || {
        pool.allocation_unit(
            Resources {
                bytes: 100,
                ..Default::default()
            },
            &AtomicBool::new(false),
        )
        .unwrap()
    });
    drop(held);
    drop(worker.join().unwrap());
    assert_eq!(root.snapshot().0, Resources::default());
}
