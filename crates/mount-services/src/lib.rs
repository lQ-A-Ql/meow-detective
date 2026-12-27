//! Case-bound read-only image mount preparation and audit.
//!
//! Mount adapters consume registered evidence; they do not reconstruct it or
//! manage operating-system mount sessions.

mod mount_service;

pub use mount_service::{
    record_image_unmount_audit, record_logical_mount_audit, record_physical_mount_audit,
    MountService, MountServiceError, PreparedPhysicalMount,
};

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;
