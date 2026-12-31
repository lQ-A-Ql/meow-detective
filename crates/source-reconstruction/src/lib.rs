//! Source reconstruction capability layer.
//!
//! Owns cluster/CEPH scope reconstruction, derived-source materialization,
//! and deleted-file recovery. It sits above
//! `evidence-access` and owns derived catalog claims. Native analysis and
//! timeline orchestration belong to `structure-runtime`.

pub mod cluster_service;
pub mod deleted_recovery;
pub mod derived_source_service;
pub mod import_batch;
pub mod storage;
pub mod structure_facts;

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;

mod source_processing;
