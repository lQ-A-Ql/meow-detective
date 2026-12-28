#![cfg_attr(not(test), deny(clippy::unwrap_used))]

//! Read-only evidence access layer.
//!
//! This crate owns the evidence-facing read surface shared by every other
//! application-service domain: source attachment and LVM expansion, partition
//! projection, source runtime factories, file browsing/enumeration, preview and
//! range readers, BitLocker runtime unlocks, mdraid reader assembly, digest and
//! hashing helpers, and the source-local catalog projection helpers used by
//! enumeration and import. It sits above `source-kernel` and
//! `ceph-reconstruction` and must never depend on `app-services`.

pub(crate) use ::ceph_reconstruction::ceph_reconstruction;

pub mod bitlocker_runtime;
pub mod bolt_reader_service;
mod btrfs_pool;
mod catalog_projection;
pub mod datasource_service;
pub mod digest_service;
pub mod file_service;
mod hash_service;
mod lvm;
mod mdraid;
mod partition_capabilities;
mod partition_query_service;
mod partition_storage_service;
pub mod source_runtime;
pub mod storage_pools;
pub mod structure_access;
mod structure_observation;
pub(crate) mod text_service;

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;

mod catalog_build;
mod import_precheck;
