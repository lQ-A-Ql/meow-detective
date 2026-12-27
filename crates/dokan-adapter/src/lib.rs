//! Windows Dokan adapters for read-only evidence trees and session-owned COW extents.
#![cfg(windows)]

mod extent;
mod lifecycle;
mod logical;
mod volume;

pub use extent::start as mount_extent;
pub use lifecycle::DokanMount;
pub use logical::start as mount_logical;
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
