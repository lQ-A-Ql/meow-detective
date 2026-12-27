mod audit;
mod cache;
mod catalog;
mod directory_cache;
mod error;
mod filesystem_factory;
mod handle;
mod open;
mod physical;
mod service;
mod source_validation;

pub use audit::{record_image_unmount_audit, record_logical_mount_audit};
pub use error::MountServiceError;
pub use physical::record_physical_mount_audit;
use physical::{prepare_physical_mount_source, PreparedPhysicalImageKind};
pub use service::{MountService, PreparedPhysicalMount};
