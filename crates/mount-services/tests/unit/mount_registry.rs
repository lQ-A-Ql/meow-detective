use crate::{MountBackendError, MountRegistryError};
use domain::error::ServiceErrorCategory;

#[test]
fn invalid_mount_points_are_validation_errors() {
    let error = MountRegistryError::Backend(MountBackendError::InvalidMountPoint(
        "drive is occupied".to_string(),
    ));
    assert!(matches!(
        error.category(),
        domain::error::ErrorCategory::Validation
    ));
}
