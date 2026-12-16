//! Source-scoped detail repositories.
//!
//! These repositories read and write the per-source `source.db` control tables
//! and the sibling `source.fjall` detail store. They are owned by this crate;
//! `persistence-sqlite` keeps only app.db / case-graph.sqlite repositories plus
//! the generic connection and migration utilities.

pub mod artifact_repo;
pub mod catalog_file_repo;
pub mod ceph_fs_namespace_repo;
pub mod content_index_repo;
pub mod correlation_repo;
pub mod file_repo;
pub mod infrastructure_network_fact_repo;
pub mod observation_repo;
pub mod physical_content_repo;
pub(crate) mod record_mapping;
pub(crate) mod staging_repo;
pub mod systemd_unit_repo;
pub mod timeline_repo;

pub use crate::staging::StagingRepo;

pub mod analysis_scan_repo;
pub mod ceph_bluefs_replay_repo;
pub mod ceph_bluefs_repo;
pub mod ceph_bluestore_omap_repo;
pub mod ceph_bluestore_semantic_repo;
pub mod ceph_fs_capability_repo;
pub mod ceph_fs_journal_repo;
pub mod ceph_fs_metadata_inventory_repo;
pub mod ceph_fs_namespace_assembly_repo;
pub mod ceph_osd_device_binding_repo;
pub mod ceph_osd_repo;
pub mod ceph_rocksdb_latest_state_repo;
pub mod ceph_rocksdb_repo;
pub mod ceph_rocksdb_sst_repo;
pub mod ceph_rocksdb_wal_repo;
pub mod deleted_recovery_repo;
pub mod filesystem_locator_repo;
pub mod linux_evidence_facts_repo;
pub(crate) mod ntfs_staging_paths;
pub(crate) mod ntfs_staging_repo;
pub mod source_meta_repo;
pub mod timeline_projection_repo;

pub mod datasource_repo;

pub mod graph_repo;

pub mod cephfs_projection_ops;

pub mod timeline_projection_ops;
