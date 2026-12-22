use super::*;
use source_kernel::resources::{ResourcePool, Resources, MIB};
use std::sync::atomic::AtomicBool;

fn root() -> ResourcePool {
    ResourcePool::new(Resources {
        bytes: 1536 * MIB,
        metadata: 1536 * MIB,
        catalogs: 2,
        ..Default::default()
    })
}

#[test]
fn bootstrap_keeps_no_lifetime_floor_and_charges_two_phases_independently() {
    let root = root();
    let _routing = root.enter();
    let first = admit(&AtomicBool::new(false), None).unwrap();
    let second = admit(&AtomicBool::new(false), None).unwrap();
    assert_eq!(root.snapshot().0, Resources::default());
    let first_phase = first
        .pool()
        .try_acquire(
            Resources {
                bytes: 8 * MIB,
                catalogs: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let second_phase = second
        .pool()
        .try_acquire(
            Resources {
                bytes: 28 * MIB,
                catalogs: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, 36 * MIB);
    assert_eq!(root.snapshot().0.catalogs, 2);
    drop(first_phase);
    drop(second_phase);
    drop(first);
    drop(second);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn ordinary_bootstrap_cancel_and_expired_deadline_return_without_reservation() {
    let root = root();
    let _routing = root.enter();
    assert!(matches!(
        admit(&AtomicBool::new(true), None),
        Err(super::super::StructureRunServiceError::Bootstrap(
            StructureIntakeServiceError::Input(TargetFailure::Cancelled {
                scope: CancellationScope::Source
            })
        ))
    ));
    assert!(matches!(
        admit(&AtomicBool::new(false), Some(1)),
        Err(super::super::StructureRunServiceError::Bootstrap(
            StructureIntakeServiceError::Input(TargetFailure::DeadlineExceeded)
        ))
    ));
    assert_eq!(root.snapshot().0, Resources::default());
}
