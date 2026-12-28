//! Case-bound read-only image preparation, mount lifetime and audit.

mod mount_backend;
mod mount_registry;
mod mount_service;
mod physical_mount_registry;

pub use evidence_mount::MountReadPolicy;
pub use mount_backend::MountBackendError;
pub use mount_registry::{MountRegistry, MountRegistryError};
pub use mount_service::{
    record_image_unmount_audit, record_logical_mount_audit, record_physical_mount_audit,
    MountService, MountServiceError, PreparedPhysicalMount,
};
pub use physical_mount_registry::{PhysicalMountRegistry, PhysicalMountRegistryError};

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;
