mod fixtures;
pub(crate) mod sql_support;

#[path = "source_ceph.rs"]
mod source_ceph;

#[path = "contracts/analysis_generation_gc.rs"]
mod analysis_generation_gc;
#[path = "contracts/analysis_scan_repo.rs"]
mod analysis_scan_repo;
#[path = "contracts/android_analysis_schema.rs"]
mod android_analysis_schema;
#[path = "contracts/catalog_file_repo.rs"]
mod catalog_file_repo;
#[path = "contracts/ceph_fs_namespace_repo.rs"]
mod ceph_fs_namespace_repo;
#[path = "contracts/connection.rs"]
mod connection;
#[path = "contracts/current_generation.rs"]
mod current_generation;
#[path = "contracts/deleted_recovery_repo.rs"]
mod deleted_recovery_repo;
#[path = "contracts/file_entry_archive_schema.rs"]
mod file_entry_archive_schema;
#[path = "contracts/file_entry_encrypted_schema.rs"]
mod file_entry_encrypted_schema;
#[path = "contracts/file_entry_read_only_schema.rs"]
mod file_entry_read_only_schema;
#[path = "contracts/file_entry_unix_mode_schema.rs"]
mod file_entry_unix_mode_schema;
#[path = "contracts/filesystem_locator_repo.rs"]
mod filesystem_locator_repo;
#[path = "contracts/fjall_source_detail.rs"]
mod fjall_source_detail;
#[path = "contracts/graph_index_migration.rs"]
mod graph_index_migration;
#[path = "contracts/linux_evidence_facts_repo.rs"]
mod linux_evidence_facts_repo;
#[path = "contracts/long_path.rs"]
mod long_path;
#[path = "contracts/migration_version_order.rs"]
mod migration_version_order;
#[path = "contracts/ntfs_path_projection.rs"]
mod ntfs_path_projection;
#[path = "contracts/ntfs_staging_cost.rs"]
mod ntfs_staging_cost;
#[path = "contracts/ntfs_staging_lifecycle.rs"]
mod ntfs_staging_lifecycle;
#[path = "contracts/optimization_staging.rs"]
mod optimization_staging;
#[path = "contracts/read_operation.rs"]
mod read_operation;
#[path = "contracts/snapshot_analysis_results.rs"]
mod snapshot_analysis_results;
#[path = "contracts/source_commit_fence.rs"]
mod source_commit_fence;
#[path = "contracts/source_db.rs"]
mod source_db;
#[path = "contracts/source_detail_registry_hives.rs"]
mod source_detail_registry_hives;
#[path = "contracts/source_detail_repo_fail_closed.rs"]
mod source_detail_repo_fail_closed;
#[path = "contracts/source_detail_staging.rs"]
mod source_detail_staging;
#[path = "contracts/source_meta_repo.rs"]
mod source_meta_repo;
#[path = "contracts/source_migration_version.rs"]
mod source_migration_version;
#[path = "contracts/source_native_reader_adapters.rs"]
mod source_native_reader_adapters;
#[path = "contracts/staging_attach.rs"]
mod staging_attach;
#[path = "contracts/staging_completion.rs"]
mod staging_completion;
#[path = "contracts/staging_reset.rs"]
mod staging_reset;
#[path = "contracts/timeline_projection_meta_repo.rs"]
mod timeline_projection_meta_repo;
