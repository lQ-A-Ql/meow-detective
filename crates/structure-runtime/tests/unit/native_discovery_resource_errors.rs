use super::*;
use source_kernel::resources::ResourcePool;
use source_kernel::resources::Resources;

#[test]
fn collection_and_btrfs_keep_content_conflicts_and_cancellation() {
    use domain::structure::{CancellationScope, TargetFailure};
    use evidence_access::datasource_service::CollectionPlanError;
    use evidence_access::source_runtime::ContentError;
    use pools::BtrfsSourceError;

    for error in [
        CollectionPlanError::Content(ContentError::Changed),
        CollectionPlanError::Btrfs(BtrfsSourceError::Content(ContentError::InvalidIdentity)),
    ] {
        assert!(matches!(
            collection_error(error),
            RuntimeError::Target(TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged
            })
        ));
    }
    assert!(matches!(
        btrfs_error(BtrfsSourceError::Content(ContentError::Cancelled)),
        RuntimeError::Target(TargetFailure::Cancelled {
            scope: CancellationScope::Target
        })
    ));
}

#[test]
fn collection_lvm_contention_returns_to_runtime_admission() {
    let pool = ResourcePool::new(Resources {
        bytes: 4096,
        ..Default::default()
    });
    let occupied = pool
        .try_acquire(
            Resources {
                bytes: 4096,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let error = pool
        .try_acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None,
        )
        .err()
        .unwrap();
    let runtime = collection_error(
        evidence_access::datasource_service::CollectionPlanError::Lvm(fs_lvm::LvmError::Io(
            error.into_io(),
        )),
    );
    assert!(super::super::super::proof_state::is_admission_busy(
        &runtime
    ));
    drop(occupied);
    assert_eq!(pool.snapshot().0, Resources::default());
}
