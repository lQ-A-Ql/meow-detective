use super::{namespace_preparation_bytes, LineagePreparation, NativeNamespacePages};
use source_kernel::resources::{ResourceError, ResourcePool, Resources};
use std::sync::atomic::AtomicBool;

#[test]
fn native_namespace_budget_covers_the_larger_validation_or_lineage_phase() {
    assert_eq!(
        namespace_preparation_bytes(1024 * 1024, 512 * 1024),
        Some(7680 * 1024)
    );
    assert_eq!(
        namespace_preparation_bytes(4096, 64 * 1024),
        Some(448 * 1024)
    );
    assert_eq!(namespace_preparation_bytes(u64::MAX, 4096), None);
}

#[test]
fn native_namespace_reservation_defers_before_paging_and_covers_overlapping_grants() {
    let cancel = AtomicBool::new(false);
    let page = 1024 * 1024;
    let bytes = namespace_preparation_bytes(page, page).unwrap();
    let resources = Resources {
        bytes,
        cpu: 1,
        ..Default::default()
    };
    let pool = ResourcePool::new(resources);
    let activity = pool.bounded_scope(resources, None).unwrap();
    let pressure = pool
        .try_acquire(
            Resources {
                bytes: 1,
                cpu: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert!(matches!(
        activity.pool().try_workspace(resources, &cancel),
        Err(ResourceError::Busy)
    ));
    assert_eq!(activity.pool().snapshot().0, Resources::default());
    drop(pressure);
    let workspace = activity.pool().try_workspace(resources, &cancel).unwrap();
    let child = workspace.pool();
    let writer = child
        .try_acquire(
            Resources {
                bytes: LineagePreparation::working_set_bytes(page).unwrap(),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let input = child
        .try_acquire(
            Resources {
                bytes: NativeNamespacePages::working_set_bytes(page).unwrap(),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let facts = child
        .try_acquire(
            Resources {
                bytes: super::super::namespace::fact_working_set_bytes(page).unwrap(),
                cpu: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(child.snapshot().0, resources);
    drop((writer, input, facts, workspace));
    assert_eq!(pool.snapshot().0, Resources::default());
}
