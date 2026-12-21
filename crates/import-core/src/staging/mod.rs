//! Staging lifecycle for parallel filesystem enumeration.

mod cleanup;
mod error;
mod merge;
mod partition_root;
mod schema;
mod writer;

pub use cleanup::cleanup_staging;
pub use error::StagingError;
pub(crate) use merge::{catalog_merge, finish_enumeration, StagingMergeStats};
pub use schema::{
    open_partition_staging, staging_db_path, staging_dir, ImportPhase, PartitionEntry,
    PartitionOutput, PartitionStatus, StagingManifest,
};
pub use writer::{get_staging_meta, set_staging_meta};
