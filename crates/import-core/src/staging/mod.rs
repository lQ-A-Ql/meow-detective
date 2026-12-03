//! Staging lifecycle for parallel filesystem enumeration.

mod cleanup;
mod error;
mod merge;
mod partition_root;
mod schema;
mod writer;

pub use cleanup::cleanup_staging;
pub use error::StagingError;
pub use merge::{
    merge_all_staging_to_main, merge_all_staging_to_main_with_cancel,
    merge_all_staging_to_main_with_catalog, merge_all_staging_to_main_with_stats,
    StagingMergeStats,
};
pub use schema::{
    enum_staging_db_path, open_enum_staging, open_partition_staging, staging_db_path, staging_dir,
    ImportPhase, PartitionEntry, PartitionStatus, StagingManifest,
};
pub use writer::{
    get_staging_meta, reset_partition_staging, set_staging_meta, staging_db_row_count,
};
