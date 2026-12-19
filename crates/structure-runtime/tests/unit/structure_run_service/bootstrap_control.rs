use super::*;
use source_kernel::resources::{ResourcePool, Resources, MIB};
use std::sync::atomic::AtomicBool;

fn root() -> ResourcePool {
    ResourcePool::new(Resources {
        bytes: 1536 * MIB,
        metadata: 1536 * MIB,
        ..Default::default()
    })
}

#[test]
fn ordinary_bootstrap_keeps_no_lifetime_parse_floor_and_two_phase_estimates_fit() {
    let root = root();
    let _routing = root.enter();
    let first = admit(
        StructureBootstrapSourceKind::RawFile,
        &AtomicBool::new(false),
        None,
    )
    .unwrap();
    let second = admit(
        StructureBootstrapSourceKind::E01File,
        &AtomicBool::new(false),
        None,
    )
    .unwrap();
    assert_eq!(root.snapshot().0, Resources::default());
    let first_phase = first
        .pool()
        .acquire(
            Resources {
                bytes: 560 * MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let second_phase = second
        .pool()
        .acquire(
            Resources {
                bytes: 560 * MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(root.snapshot().0.bytes, 1120 * MIB);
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
    assert!(admit(
        StructureBootstrapSourceKind::RawFile,
        &AtomicBool::new(true),
        None
    )
    .is_err());
    assert!(admit(
        StructureBootstrapSourceKind::E01File,
        &AtomicBool::new(false),
        Some(1)
    )
    .is_err());
    assert_eq!(root.snapshot().0, Resources::default());
}
