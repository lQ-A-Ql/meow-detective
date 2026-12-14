//! Read-only emulation preflight, guest OS probing, media planning, and
//! parent-disk preparation layered on `evidence-access` and `evidence-emulation`.

mod emulation;
mod emulation_boot_binding;
mod emulation_boot_inventory;
mod emulation_linux;
mod emulation_linux_boot;
mod emulation_linux_controller;
mod emulation_linux_network;
mod emulation_linux_services;
mod emulation_media;
mod emulation_media_preflight;
mod emulation_media_reader;
mod emulation_parent;
mod emulation_resources;
mod emulation_root_binding;
mod error;
mod preflight_cache;

pub use emulation::emulation_preflight;
pub use emulation_linux::LinuxGuestProfile;
pub use emulation_media::{media_source_scope, plan_emulation_media, EmulationMediaPlan};
pub use emulation_parent::PreparedEmulationParent;
pub use emulation_resources::{
    EmulationService, PreparedEmulationMedium, PreparedEmulationResources,
};
pub use error::EmulationPlanError;
pub use preflight_cache::{clear_emulation_preflight_cache, Facts as EmulationPreflightFacts};
