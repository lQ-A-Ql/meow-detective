//! BlueStore and RocksDB wire decoding primitives for the Ceph metadata path.
//!
//! Import *orchestration* stays in `app-services`; this module only owns the
//! read-only decoders and reducers that the orchestration layer drives.

mod ceph_bluefs_file_reader;
mod ceph_bluefs_records;
mod ceph_bluefs_replay;
mod ceph_bluestore_omap;
mod ceph_bluestore_omap_records;
mod ceph_bluestore_semantic;
mod ceph_device_binding;
mod ceph_rocksdb_control_files;
mod ceph_rocksdb_digest;
mod ceph_rocksdb_inventory;
mod ceph_rocksdb_latest_state;
mod ceph_rocksdb_merge;
mod ceph_rocksdb_range_state;
mod ceph_rocksdb_records;
mod ceph_rocksdb_sharding;
mod ceph_rocksdb_sst_inventory;
mod ceph_rocksdb_sst_locator;
mod ceph_rocksdb_sst_reader;
mod ceph_rocksdb_sst_records;
mod ceph_rocksdb_wal_inventory;
mod ceph_rocksdb_wal_locator;
mod error;

pub use error::CephMetadataError;

pub use ceph_bluefs_file_reader::BluefsExtentReader;
pub use ceph_bluefs_records::build_bluefs_aggregate;
pub use ceph_bluefs_replay::{replay_bluefs_log, BluefsReplayFile, BluefsReplaySnapshot};
pub use ceph_bluestore_omap::{
    BlueStoreOmapError, BlueStoreOmapFragment, BlueStoreOmapLimits, BlueStoreOmapOwner,
    BlueStoreOmapOwnerKind, BlueStoreOmapPoolScope, BlueStoreOmapScope, BlueStoreOmapScopeRecord,
    BlueStoreOmapSnapshot, BlueStoreRbdDirectoryMapping, BlueStoreRbdHeader,
};
pub use ceph_bluestore_omap_records::build_omap_aggregate;
pub use ceph_device_binding::build_device_binding;
pub use ceph_rocksdb_inventory::{inventory_rocksdb_manifest, RocksdbInventoryAggregate};
