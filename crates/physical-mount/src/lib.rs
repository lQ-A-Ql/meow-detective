//! Read-only physical-disk presentation for forensic images.

mod capability;
mod error;
mod lifecycle;
mod target;

#[cfg(windows)]
mod windows_initiator;
#[cfg(windows)]
mod windows_service;

pub use capability::{physical_mount_capability, PhysicalMountCapability};
pub use error::PhysicalMountError;
pub use lifecycle::PhysicalMount;

#[cfg(windows)]
pub(crate) fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
