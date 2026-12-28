//! Windows Dokan adapters for read-only evidence trees and session-owned COW extents.
#![cfg(windows)]
#![cfg(any(feature = "logical", feature = "extent"))]

#[cfg(feature = "extent")]
mod extent;
mod lifecycle;
#[cfg(feature = "logical")]
mod logical;
mod volume;

#[cfg(feature = "extent")]
pub use extent::start as mount_extent;
pub use lifecycle::DokanMount;
#[cfg(feature = "logical")]
pub use logical::start as mount_logical;
#[cfg(feature = "extent")]
pub use volume::is_reparse_point;

#[derive(Debug, thiserror::Error)]
pub enum DokanError {
    #[error("invalid mount point: {0}")]
    InvalidMountPoint(String),
    #[error("Dokan mount failed: {0}")]
    Backend(String),
    #[error("Dokan mount startup timed out")]
    StartupTimeout,
}
