//! Bounded, temporary RocksDB mutation storage for source recovery.
//!
//! The spool owns its private database and removes it when dropped. Callers submit
//! typed mutations, seal the spool, and visit ordered rows through typed readers.
//! Decoding and latest-state reduction remain with the recovery caller.

mod error;
mod models;
mod reader;
mod row;
mod schema;
mod spool;
mod write;

pub use error::RecoverySpoolError;
pub use models::{
    SpoolPoint, SpoolPointInput, SpoolPointRef, SpoolProvenance, SpoolRange, SpoolRangeInput,
    SpoolSourceKind,
};
pub use reader::RocksdbRecoverySpoolReader;
pub use spool::RocksdbRecoverySpool;

const SPOOL_SCHEMA_VERSION: u32 = 1;
const MAX_POINT_MUTATIONS: u64 = 5_000_000;
const MAX_RANGE_TOMBSTONES: u64 = 500_000;
const MAX_RESIDENT_RANGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_RAW_BYTES: u64 = 8 * 1024 * 1024 * 1024;
