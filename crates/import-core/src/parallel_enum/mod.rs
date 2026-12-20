//! Parallel filesystem enumeration.
//!
//! Workers prepare direct NTFS catalogs or generic partition checkpoints.
//! The coordinator owns the source catalog writer.

mod batch_sink;
mod coordinator;
mod error;
mod ntfs;
mod ntfs_plan;
mod partition_enumeration;
mod partition_queue;
mod partition_work;
mod progress;

pub(crate) use coordinator::enumerate_partitions_profiled;
pub use coordinator::{effective_worker_count, resolve_worker_count};
pub use error::ParallelEnumError;
pub use ntfs_plan::{NtfsPartitionPlan, PartitionEnumStrategy};
pub use partition_work::{PartitionResult, PartitionWork};

pub(crate) use ntfs::from_reader;

#[cfg(test)]
#[path = "../../tests/unit/parallel_enum/mod.rs"]
mod tests;
