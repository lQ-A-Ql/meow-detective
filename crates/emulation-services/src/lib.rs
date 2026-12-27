//! Controlled-emulation services.
//!
//! Owns session preparation, VMware control, resource cleanup, and the
//! bypass, EFI fallback, filesystem-repair and OS-data cleanup workflows
//! layered on the copy-on-write virtual disks from
//! `evidence-emulation`. It sits above `evidence-access` and `source-kernel`
//! and must never depend on `app-services` or Tauri.

mod emulation_backend;
pub mod emulation_bypass;
pub mod emulation_cow_reader;
pub mod emulation_efi_fallback;
pub(crate) mod emulation_ext4_repair;
pub mod emulation_fs_repair;
pub mod emulation_linux_bypass;
pub mod emulation_lvm_view;
pub mod emulation_osdata;
pub mod emulation_plan;
pub mod emulation_registry;
mod lvm_mapping;

#[cfg(windows)]
pub use emulation_backend::initialize_dokan;

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;

pub use evidence_block::BlockDeviceError;
