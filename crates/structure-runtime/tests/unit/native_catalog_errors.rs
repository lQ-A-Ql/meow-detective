use domain::structure::{ResourceKind, TargetFailure};
use import_core::native_catalog_service::NativeCatalogError;
use source_kernel::resource_budget::ResourceError;

use super::{catalog_error, RuntimeError};

#[test]
fn catalog_command_and_snapshot_busy_preserve_the_resource_admission_type() {
    assert!(crate::structure_runtime::proof_state::is_admission_busy(
        &catalog_error(NativeCatalogError::Resource(ResourceError::Busy))
    ));
    assert!(crate::structure_runtime::proof_state::is_admission_busy(
        &catalog_error(NativeCatalogError::Io(ResourceError::Busy.into_io()))
    ));
}

#[test]
fn actual_resource_errors_restore_exact_domain_limits() {
    for resource in [
        ResourceKind::Bytes,
        ResourceKind::Metadata,
        ResourceKind::Readers,
        ResourceKind::Handles,
        ResourceKind::Workers,
        ResourceKind::Cpu,
        ResourceKind::Catalogs,
        ResourceKind::IoDomains,
        ResourceKind::ActiveWork,
        ResourceKind::DependencyDepth,
        ResourceKind::MappingNodes,
        ResourceKind::ReadOperations,
        ResourceKind::DependencyEdges,
    ] {
        let required = u64::MAX;
        let limit = 9_007_199_254_740_993;
        let error = catalog_error(NativeCatalogError::Resource(ResourceError::Limit {
            resource,
            required,
            limit,
        }));
        let RuntimeError::Target(failure) = error else {
            panic!("actual resource failure must remain a target failure: {error:?}");
        };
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
