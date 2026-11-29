use super::*;

#[test]
fn workspace_borrows_idle_memory_and_releases_the_expanded_reservation() {
    let root = ResourcePool::new(Resources {
        bytes: 4 * WORKSPACE_BYTES,
        workers: 64,
        ..Default::default()
    });
    let first = root.workspace(&AtomicBool::new(false)).unwrap();
    let second = root.workspace(&AtomicBool::new(false)).unwrap();
    let working = first
        .pool()
        .acquire(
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
        second.pool().acquire(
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
        .map(|_| root.workspace(&AtomicBool::new(false)).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(root.snapshot().0.bytes, 3 * WORKSPACE_BYTES);
    assert!(matches!(
        root.acquire(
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
    let workspace = root.workspace(&AtomicBool::new(false)).unwrap();
    let allocation = workspace
        .pool()
        .acquire(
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
