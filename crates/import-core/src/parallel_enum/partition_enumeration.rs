use super::batch_sink::{enumerate_catalog_to_staging, enumerate_fs_to_staging, EnumerationStats};
use super::error::ParallelEnumError;
use super::ntfs::enumerate_ntfs_mft_to_staging;
use super::{PartitionEnumStrategy, PartitionWork};
use crate::import_pipeline::profile::PhaseRecorder;
use evidence_access::file_service::FilesystemFactory;
use evidence_access::file_service::WalkReader;
use persistence_source::staging::StagingSession;
use std::sync::atomic::AtomicBool;

pub(super) fn enumerate_partition(
    conn: &mut StagingSession,
    partition: &PartitionWork,
    data_source_id: &str,
    cancel_token: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    progress_cb: Option<&dyn Fn(u64, u64)>,
    profile: &mut PhaseRecorder,
) -> Result<EnumerationStats, ParallelEnumError> {
    ParallelEnumError::check_active(cancel_token, deadline_unix_ms)?;
    let _cpu = if matches!(
        &partition.strategy,
        PartitionEnumStrategy::NtfsDeferred(_) | PartitionEnumStrategy::Factory(_)
    ) {
        None // MFT and catalog directory producers admit each execution separately.
    } else {
        Some(
            source_kernel::resources::current_pool()
                .wait_for(
                    source_kernel::resources::Resources {
                        cpu: 1,
                        ..Default::default()
                    },
                    cancel_token,
                )
                .map_err(|error| ParallelEnumError::Io(error.into_io()))?,
        )
    };
    match &partition.strategy {
        PartitionEnumStrategy::NtfsDeferred(plan) => {
            plan.validate(partition)?;
            enumerate_ntfs_mft_to_staging(
                conn,
                partition,
                data_source_id,
                cancel_token,
                deadline_unix_ms,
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
            deadline_unix_ms,
            progress_cb,
        ),
        PartitionEnumStrategy::Factory(factory) => enumerate_factory(
            conn,
            partition,
            factory,
            data_source_id,
            cancel_token,
            deadline_unix_ms,
            progress_cb,
        ),
    }
}

fn enumerate_factory(
    conn: &mut StagingSession,
    partition: &PartitionWork,
    factory: &FilesystemFactory,
    data_source_id: &str,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    progress: Option<&dyn Fn(u64, u64)>,
) -> Result<EnumerationStats, ParallelEnumError> {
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
    let mut admitted = evidence_access::datasource_service::prepare_readers(
        factory,
        requested,
        evidence.reader_memory_bound(),
        0,
        scope.as_deref(),
        cancel,
    )?;
    let root = admitted.readers[0].root()?;
    enumerate_catalog_to_staging(
        conn,
        WalkReader::Prepared {
            readers: std::mem::take(&mut admitted.readers),
        },
        root.path,
        data_source_id,
        partition.index,
        cancel,
        deadline_unix_ms,
        progress,
    )
}
