//! Read-only Ceph reconstruction capability layer.
//!
//! This crate owns the business-neutral Ceph reconstruction surface: RBD/CephFS
//! object reconstruction over source databases, BlueStore and RocksDB wire
//! decoding for the metadata-only evidence path, and the Ceph scope coverage
//! report artifacts. Callers supply revision guards and case-bound image access.

pub mod ceph_reconstruction;
pub mod cluster_scope;
pub mod import_pipeline;
