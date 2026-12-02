//! Native import enumeration, source publication and progress components.

mod artifact_categories;
mod cancellation;
pub(crate) mod capability;
mod ceph;
mod ceph_metadata_audit;
mod ceph_persistence;
pub use ::ceph_reconstruction::import_pipeline::ceph_bluestore_omap::{
    BlueStoreOmapError, BlueStoreOmapFragment, BlueStoreOmapLimits, BlueStoreOmapOwner,
    BlueStoreOmapOwnerKind, BlueStoreOmapPoolScope, BlueStoreOmapScope, BlueStoreOmapScopeRecord,
    BlueStoreOmapSnapshot, BlueStoreRbdDirectoryMapping, BlueStoreRbdHeader,
};
pub(crate) use ::ceph_reconstruction::import_pipeline::{
    ceph_bluefs_file_reader, ceph_bluefs_records, ceph_bluefs_replay, ceph_bluestore_omap_records,
    ceph_device_binding, ceph_rocksdb_inventory,
};
pub(crate) mod context;
mod emit;
mod failure_state;
pub(crate) mod fjall_projection;
pub use fjall_projection::begin_partition_projection;
pub(crate) use fjall_projection::{
    mark_catalog_projection_seeded, mirror_analysis_records_before_sqlite_commit,
    mirror_catalog_records_from_connection, mirror_partition_data_for_import,
};
pub mod options;
pub mod partition;
pub(crate) mod phases;
pub(crate) mod profile;
pub(crate) mod progress;
pub(crate) mod resource_error;
pub(crate) mod runtime;
pub(crate) mod setup;
pub(crate) mod source_publication;
pub(crate) mod source_revision;

pub use artifact_categories::artifact_extraction_categories;
pub use cancellation::job_cancellation_dto;
pub use context::source_import_operation_id;
pub use emit::{ImportEventSink, NoopImportEventSink};
pub use options::{ImportJobOptions, JobOutcomeCounts};
pub use partition::{
    build_partition_work, enumerate_partition_with_fs, format_partition_progress_detail,
    format_partition_record_root_name, format_partition_root_name, PartitionEnumerationRequest,
};
pub use profile::progress::import_phase_progress_from_profile;
pub use profile::results::{cache_statuses_from_profile, partial_results_from_profile};
pub use profile::{ImportProfileOutputError, ImportProfiler};
