//! Staging lifecycle for parallel filesystem enumeration.

mod cleanup;
mod error;
mod merge;
mod partition_root;
mod schema;
mod writer;

#[cfg(test)]
pub(crate) use crate::tests::staging_support::merge_all_staging_to_main_with_catalog;
pub use cleanup::cleanup_staging;
pub use error::StagingError;
pub(crate) use merge::catalog_merge;
pub(crate) use merge::finish_enumeration;
#[cfg(test)]
pub(crate) use merge::StagingMergeStats;
pub use schema::{
    open_partition_staging, staging_db_path, staging_dir, ImportPhase, PartitionEntry,
    PartitionOutput, PartitionStatus, StagingManifest,
};
pub use writer::{get_staging_meta, set_staging_meta};
