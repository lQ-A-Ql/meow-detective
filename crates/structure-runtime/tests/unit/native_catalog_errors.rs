use domain::structure::{ResourceKind, TargetFailure};
use import_core::native_catalog_service::NativeCatalogError;
use source_kernel::resource_budget::ResourceError;

use super::{catalog_error, RuntimeError};

#[test]
fn catalog_command_and_snapshot_busy_preserve_the_resource_admission_type() {
    let command = transport::CommandError::from_typed_service_error(ResourceError::Busy);
    assert_eq!(command.code, "RESOURCE_BUSY");
    assert!(crate::structure_runtime::proof_state::is_admission_busy(
        &catalog_error(NativeCatalogError::Operation(command))
    ));
    assert!(crate::structure_runtime::proof_state::is_admission_busy(
        &catalog_error(NativeCatalogError::Io(ResourceError::Busy.into_io()))
    ));
}

#[test]
fn actual_resource_errors_restore_exact_domain_limits_from_public_decimal_details() {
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
        let command = transport::CommandError::from_typed_service_error(ResourceError::Limit {
            resource,
            required,
            limit,
        });
        let details = command.details.as_ref().unwrap();
        assert_eq!(details["required"], required.to_string());
        assert_eq!(details["limit"], limit.to_string());
        let error = catalog_error(NativeCatalogError::Operation(command));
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

#[test]
fn resource_error_details_require_the_current_canonical_decimal_schema() {
    for (required, limit) in [
        (serde_json::json!(u64::MAX), serde_json::json!("1")),
        (serde_json::json!("01"), serde_json::json!("0")),
        (
            serde_json::json!("18446744073709551616"),
            serde_json::json!("1"),
        ),
        (serde_json::json!("1"), serde_json::json!("1")),
        (serde_json::json!("1"), serde_json::json!("2")),
    ] {
        let mut command = transport::CommandError::from_typed_service_error(ResourceError::Limit {
            resource: ResourceKind::Bytes,
            required: 2,
            limit: 1,
        });
        command.details = Some(Box::new(serde_json::json!({
            "kind":"resource_limit","resource":"bytes","required":required,"limit":limit,
        })));
        assert!(matches!(
            catalog_error(NativeCatalogError::Operation(command)),
            RuntimeError::InvalidOutput
        ));
    }
}
