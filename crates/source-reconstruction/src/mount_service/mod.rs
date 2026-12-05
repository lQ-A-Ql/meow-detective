mod audit;
mod cache;
mod catalog;
mod directory_cache;
mod emulation;
mod emulation_boot_binding;
mod emulation_boot_inventory;
mod emulation_layout;
mod emulation_linux;
mod emulation_linux_boot;
mod emulation_linux_controller;
mod emulation_linux_network;
mod emulation_linux_services;
mod emulation_media;
mod emulation_media_preflight;
mod emulation_media_reader;
mod emulation_parent;
mod emulation_root_binding;
mod error;
mod filesystem_factory;
mod handle;
mod open;
mod physical;
mod preflight_cache;
mod preflight_identity;
mod source_validation;

pub use audit::{record_image_unmount_audit, record_logical_mount_audit};
pub use emulation::{emulation_preflight, prepare_emulation_source, PreparedEmulationSource};
pub use emulation_layout::prepare_emulation_disk_layout;
pub use emulation_linux::LinuxGuestProfile;
pub use emulation_media::{media_source_scope, plan_emulation_media, EmulationMediaPlan};
pub use emulation_media_reader::prepare_media_parent;
pub use emulation_parent::{prepare_emulation_parent, PreparedEmulationParent};
pub use error::MountServiceError;
pub use open::prepare_mount_session;
pub use physical::{
    prepare_physical_mount_source, record_physical_mount_audit, PreparedPhysicalImageKind,
    PreparedPhysicalMountSource,
};
pub use preflight_cache::{
    clear_emulation_preflight_cache, prepare_emulation_preflight, Facts as EmulationPreflightFacts,
};
pub use source_kernel::source_runtime::read_scope::SourceReadScope as EmulationSourceScope;
