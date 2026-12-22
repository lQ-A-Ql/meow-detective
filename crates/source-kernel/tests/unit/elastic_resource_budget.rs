use super::*;

#[test]
fn workspace_borrows_idle_memory_and_releases_the_expanded_reservation() {
    let root = ResourcePool::new(Resources {
        bytes: 4 * WORKSPACE_BYTES,
        workers: 64,
        ..Default::default()
    });
    let first = root
        .workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
        .unwrap();
    let second = root
        .workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
        .unwrap();
    let working = first
        .pool()
        .try_acquire(
            Resources {
                bytes: 2 * WORKSPACE_BYTES,
                workers: 32,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, 3 * WORKSPACE_BYTES);
    assert_eq!(root.snapshot().0.workers, 32);
    assert!(matches!(
        second.pool().try_acquire(
            Resources {
                bytes: 3 * WORKSPACE_BYTES,
                ..Default::default()
            },
            None
        ),
        Err(ResourceError::Busy)
    ));
    drop(first);
    assert_eq!(root.snapshot().0.bytes, 3 * WORKSPACE_BYTES);
    drop(working);
    assert_eq!(root.snapshot().0.bytes, WORKSPACE_BYTES);
    drop(second);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn multiple_workspaces_share_memory_without_a_storage_worker_cap() {
    let root = ResourcePool::new(Resources {
        bytes: 3 * WORKSPACE_BYTES,
        ..Default::default()
    });
    let jobs = (0..3)
        .map(|_| {
            root.workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(root.snapshot().0.bytes, 3 * WORKSPACE_BYTES);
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
    drop(jobs);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn finished_phase_returns_borrowed_memory_while_the_workspace_remains_active() {
    let root = ResourcePool::new(Resources {
        bytes: 4 * WORKSPACE_BYTES,
        ..Default::default()
    });
    let workspace = root
        .workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
        .unwrap();
    let allocation = workspace
        .pool()
        .try_acquire(
            Resources {
                bytes: 3 * WORKSPACE_BYTES,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, 3 * WORKSPACE_BYTES);
    drop(allocation);
    assert_eq!(root.snapshot().0.bytes, WORKSPACE_BYTES);
    drop(workspace);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn reduced_capacity_preserves_existing_grants_and_rejects_growth_in_each_limited_dimension() {
    let root = ResourcePool::new(Resources {
        bytes: WORKSPACE_BYTES + MIB,
        metadata: 256 * MIB,
        readers: 2,
        handles: 4,
        workers: 2,
        cpu: 2,
        catalogs: 1,
        io_domains: 1,
    });
    let workspace = root
        .workspace_for(fixture_workspace_request(), &AtomicBool::new(false))
        .unwrap();
    let existing = workspace
        .pool()
        .try_acquire(
            Resources {
                metadata: 128 * MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let granted = root.snapshot().0;
    assert_eq!(granted.bytes, WORKSPACE_BYTES);
    assert_eq!(granted.metadata, 128 * MIB);
    let reduced = Resources {
        bytes: WORKSPACE_BYTES / 2,
        metadata: 64 * MIB,
        ..root.limits()
    };
    let additional = Resources {
        readers: 1,
        handles: 2,
        workers: 1,
        cpu: 1,
        catalogs: 1,
        io_domains: 1,
        ..Default::default()
    };
    assert!(granted.plus(additional).fits_growth(granted, reduced));
    for dimension in [
        Resources {
            bytes: 1,
            ..additional
        },
        Resources {
            metadata: 1,
            ..additional
        },
        Resources {
            readers: 3,
            ..additional
        },
        Resources {
            handles: 5,
            ..additional
        },
        Resources {
            workers: 3,
            ..additional
        },
        Resources {
            cpu: 3,
            ..additional
        },
        Resources {
            catalogs: 2,
            ..additional
        },
        Resources {
            io_domains: 2,
            ..additional
        },
    ] {
        assert!(!granted.plus(dimension).fits_growth(granted, reduced));
    }
    let permit = workspace.pool().try_acquire(additional, None).unwrap();
    assert_eq!(root.snapshot().0, granted.plus(additional));
    drop(permit);
    assert_eq!(root.snapshot().0, granted);
    drop(existing);
    drop(workspace);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn nested_catalog_admission_reuses_its_workspace_floor_without_new_memory_capacity() {
    let root = ResourcePool::new(Resources {
        bytes: WORKSPACE_BYTES,
        metadata: 256 * MIB,
        catalogs: 1,
        handles: 2,
        ..Default::default()
    });
    let run = root.bounded_scope(root.limits(), None).unwrap();
    let preparation = run
        .pool()
        .workspace_for(
            Resources {
                bytes: WORKSPACE_BYTES,
                ..Default::default()
            },
            &AtomicBool::new(false),
        )
        .unwrap();
    let catalog = preparation
        .pool()
        .try_acquire(
            Resources {
                bytes: TEST_CATALOG_DEMAND,
                catalogs: 1,
                handles: 2,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let granted = root.snapshot().0;
    assert_eq!(granted.bytes, WORKSPACE_BYTES);
    assert_eq!(granted.catalogs, 1);
    assert_eq!(granted.handles, 2);
    assert!(matches!(
        root.try_acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None,
        ),
        Err(ResourceError::Busy),
    ));
    assert!(matches!(
        preparation.pool().try_acquire(
            Resources {
                catalogs: 1,
                ..Default::default()
            },
            None,
        ),
        Err(ResourceError::Busy),
    ));
    drop(preparation);
    assert_eq!(root.snapshot().0.bytes, TEST_CATALOG_DEMAND);
    drop(catalog);
    drop(run);
    assert_eq!(root.snapshot().0, Resources::default());
}
