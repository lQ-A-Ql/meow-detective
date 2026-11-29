use super::batch_sink::{enumerate_catalog_to_staging, enumerate_fs_to_staging, EnumerationStats};
use super::error::ParallelEnumError;
use super::ntfs::enumerate_ntfs_mft_to_staging;
use super::{PartitionEnumStrategy, PartitionWork};
use crate::import_pipeline::profile::PhaseRecorder;
use evidence_access::file_service::catalog_walk::{FilesystemFactory, WalkReader};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn enumerate_partition(
    conn: &rusqlite::Connection,
    partition: &PartitionWork,
    data_source_id: &str,
    cancel_token: &AtomicBool,
    progress_cb: Option<&dyn Fn(u64, u64)>,
    profile: &mut PhaseRecorder,
) -> Result<EnumerationStats, ParallelEnumError> {
    if cancel_token.load(Ordering::Acquire) {
        return Err(ParallelEnumError::Cancelled);
    }
    match &partition.strategy {
        PartitionEnumStrategy::NtfsDeferred(plan) => {
            plan.validate(partition)?;
            enumerate_ntfs_mft_to_staging(
                conn,
                partition,
                data_source_id,
                cancel_token,
                progress_cb,
                profile,
            )
        }
        PartitionEnumStrategy::Generic(filesystem) => enumerate_fs_to_staging(
            conn,
            filesystem.as_ref(),
            data_source_id,
            partition.index,
            cancel_token,
            progress_cb,
        )
        .map_err(|message| {
            ParallelEnumError::recursive(message, cancel_token.load(Ordering::Acquire))
        }),
        PartitionEnumStrategy::Factory(factory) => enumerate_factory(
            conn,
            partition,
            factory,
            data_source_id,
            cancel_token,
            progress_cb,
        ),
    }
}

fn enumerate_factory(
    conn: &rusqlite::Connection,
    partition: &PartitionWork,
    factory: &FilesystemFactory,
    data_source_id: &str,
    cancel: &AtomicBool,
    progress: Option<&dyn Fn(u64, u64)>,
) -> Result<EnumerationStats, ParallelEnumError> {
    let reader = factory()?;
    let root = reader.root()?;
    drop(reader);
    let evidence = partition
        .reader_factory
        .as_ref()
        .ok_or(ParallelEnumError::InvalidPlan)?;
    let capabilities = evidence.capabilities();
    let requested = if capabilities.independent_cursor && capabilities.stable_snapshot {
        partition
            .mft_workers
            .max(1)
            .min(capabilities.max_concurrent_readers.max(1))
    } else {
        1
    };
    let scope = evidence.reader_scope();
    let workers = crate::catalog_build::admission::reserve_workers(
        requested,
        evidence.reader_memory_bound(),
        0,
        scope.as_deref(),
        cancel,
    )?;
    enumerate_catalog_to_staging(
        conn,
        WalkReader::Factory {
            factory: factory.clone(),
            workers: workers.count,
        },
        root.path,
        data_source_id,
        partition.index,
        cancel,
        progress,
    )
    .map_err(|message| ParallelEnumError::recursive(message, cancel.load(Ordering::Acquire)))
}
