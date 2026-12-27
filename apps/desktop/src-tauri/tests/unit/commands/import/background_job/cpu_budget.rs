use source_kernel::resources::{self, ResourceScope, Resources, Workspace};

pub(super) fn configured_capacity() -> usize {
    std::env::var_os("FORENSICS_PVE_TEST_CPU_CAPACITY")
        .map(|value| {
            value
                .to_str()
                .expect("PVE CPU capacity must be Unicode")
                .parse::<std::num::NonZeroUsize>()
                .expect("PVE CPU capacity must be a positive integer")
                .get()
        })
        .unwrap_or_else(resources::default_cpu_budget)
        .min(resources::default_cpu_budget())
}

pub(super) fn enter(capacity: usize) -> (ResourceScope, Workspace) {
    let root = resources::global_pool();
    let owner = root
        .bounded_scope(
            Resources {
                cpu: capacity as u64,
                ..root.static_limits()
            },
            None,
        )
        .expect("PVE CPU budget admission");
    let routing = owner.pool().enter();
    (routing, owner)
}

#[test]
fn explicit_cpu_capacity_limits_actual_permits_and_releases_them() {
    let _budget = enter(1);
    let pool = resources::current_pool();
    assert_eq!(pool.static_limits().cpu, 1);
    let request = Resources {
        cpu: 1,
        ..Default::default()
    };
    let permit = pool.try_acquire(request, None).unwrap();
    assert!(matches!(
        pool.try_acquire(request, None),
        Err(resources::ResourceError::Busy)
    ));
    drop(permit);
    assert_eq!(pool.snapshot().0.cpu, 0);
    assert_eq!(pool.snapshot().1.cpu, 1);
}
