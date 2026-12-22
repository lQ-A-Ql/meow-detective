use domain::structure::{ResourceKind, TargetFailure};
use source_kernel::source_runtime::NamespaceSnapshotError;

use super::{namespace_error, snapshot_error, NamespaceRunError, RuntimeError};

#[test]
fn namespace_snapshot_busy_uses_scheduler_backpressure() {
    use source_kernel::resources::ResourceError;

    let error = namespace_error(NamespaceRunError::Namespace(
        NamespaceSnapshotError::Resource(ResourceError::Busy),
    ));
    assert!(super::super::super::proof_state::is_admission_busy(&error));
    assert!(matches!(
        snapshot_error(NamespaceSnapshotError::Resource(
            ResourceError::DeadlineExceeded,
        )),
        RuntimeError::Target(TargetFailure::DeadlineExceeded)
    ));
}

#[test]
fn namespace_page_limits_preserve_the_requested_amount_as_target_resource_failures() {
    let required = u64::MAX;
    let limit = 9_007_199_254_740_993;
    for (error, resource, required, limit) in [
        (
            namespace_error(NamespaceRunError::OutputBytes { required, limit }),
            ResourceKind::Bytes,
            required,
            limit,
        ),
        (
            snapshot_error(NamespaceSnapshotError::PageBytes { required, limit }),
            ResourceKind::Bytes,
            required,
            limit,
        ),
        (
            namespace_error(NamespaceRunError::Namespace(
                NamespaceSnapshotError::PageRows {
                    requested: 513,
                    limit: 512,
                },
            )),
            ResourceKind::ActiveWork,
            513,
            512,
        ),
    ] {
        let RuntimeError::Target(failure) = error else {
            panic!("namespace budget failure must remain a target failure: {error:?}");
        };
        failure.validate().unwrap();
        assert_eq!(
            failure,
            TargetFailure::ResourceLimit {
                resource,
                required,
                limit
            }
        );
    }
}
