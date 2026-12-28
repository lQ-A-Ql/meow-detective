use super::batch_sink::EnumerationStats;
use super::error::ParallelEnumError;
use super::ntfs_plan::PartitionEnumStrategy;
use super::partition_enumeration::enumerate_partition;
use crate::import_pipeline::{profile::PhaseRecorder, ImportProfiler};
use crate::staging;
use domain::import::benchmark::{ImportBenchmarkPhase as Phase, ImportBenchmarkState as State};
use evidence_core::SharedReaderFactory;
use persistence_source::staging::{EnumerationCounts, StagingRepo, StagingSession};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Work required to enumerate one partition.
pub struct PartitionWork {
    pub index: usize,
    pub name: String,
    pub fs_kind: String,
    pub strategy: PartitionEnumStrategy,
    pub source_path: PathBuf,
    pub source_kind: domain::DataSourceKind,
    pub volume_offset: u64,
    pub reader_factory: Option<SharedReaderFactory>,
    /// Maximum requested MFT readers; execution obtains shared admission dynamically.
    pub mft_workers: usize,
}

/// Result from a single partition enumeration.
pub struct PartitionResult {
    pub index: usize,
    pub file_count: u64,
    pub dir_count: u64,
    pub total_size: u64,
    pub error: Option<ParallelEnumError>,
    pub(crate) direct: Option<Box<super::ntfs::PreparedPartition>>,
    pub(crate) merged_rows: u64,
    pub(crate) directory_index_failures: u64,
}

impl PartitionResult {
    pub(super) fn cancelled(index: usize) -> Self {
        Self::failed(index, ParallelEnumError::Cancelled)
    }

    fn failed(index: usize, error: ParallelEnumError) -> Self {
        Self {
            index,
            file_count: 0,
            dir_count: 0,
            total_size: 0,
            error: Some(error),
            direct: None,
            merged_rows: 0,
            directory_index_failures: 0,
        }
    }

    fn completed(index: usize, stats: EnumerationCounts) -> Self {
        Self {
            index,
            file_count: stats.file_count,
            dir_count: stats.dir_count,
            total_size: stats.total_size,
            error: None,
            direct: None,
            merged_rows: 0,
            directory_index_failures: 0,
        }
    }
}

pub(super) fn enumerate_single_partition(
    case_root: &Path,
    data_source_id: &str,
    partition: PartitionWork,
    cancel_token: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    progress_cb: Option<&dyn Fn(u64, u64)>,
    profiler: Option<ImportProfiler>,
) -> PartitionResult {
    let index = partition.index;
    let mut profile = PhaseRecorder::new(profiler, Some(index));
    if let Err(error) = ParallelEnumError::check_active(cancel_token, deadline_unix_ms) {
        let started = profile.start();
        profile.record(
            Phase::Enumeration,
            started,
            if matches!(error, ParallelEnumError::Cancelled) {
                State::Cancelled
            } else {
                State::Failed
            },
        );
        return PartitionResult::failed(index, error);
    }
    if let PartitionEnumStrategy::NtfsDeferred(plan) = &partition.strategy {
        let started = profile.start();
        let prepared = plan.validate(&partition).and_then(|_| {
            super::ntfs::from_partition(
                &partition,
                cancel_token,
                deadline_unix_ms,
                progress_cb,
                &mut profile,
            )
        });
        return match prepared {
            Ok(direct) => {
                profile.record(Phase::Enumeration, started, State::Completed);
                let (file_count, dir_count, total_size, directory_index_failures) = direct.counts();
                PartitionResult {
                    index,
                    file_count,
                    dir_count,
                    total_size,
                    directory_index_failures,
                    direct: Some(Box::new(direct)),
                    merged_rows: 0,
                    error: None,
                }
            }
            Err(error) => {
                profile.record(Phase::Enumeration, started, State::Failed);
                if cancel_token.load(std::sync::atomic::Ordering::Relaxed) {
                    profile.cancel(Phase::Enumeration);
                }
                PartitionResult::failed(index, error)
            }
        };
    }
    let mut conn = match staging::open_partition_staging(case_root, data_source_id, index) {
        Ok(conn) => conn,
        Err(error) => {
            return PartitionResult::failed(index, error.into());
        }
    };
    if let Err(error) = StagingRepo::reset_partition_staging(&mut conn)
        .and_then(|_| staging::set_staging_meta(&conn, "status", "running"))
    {
        return PartitionResult::failed(index, error.into());
    }
    let started = profile.start();
    let result = enumerate_partition(
        &mut conn,
        &partition,
        data_source_id,
        cancel_token,
        deadline_unix_ms,
        progress_cb,
        &mut profile,
    );
    let result = finish_partition(&mut conn, index, result);
    profile.record(
        Phase::Enumeration,
        started,
        if result.error.is_none() {
            State::Completed
        } else {
            State::Failed
        },
    );
    if result.error.is_some() && cancel_token.load(std::sync::atomic::Ordering::Relaxed) {
        profile.cancel(Phase::Enumeration);
    }
    result
}

fn finish_partition(
    conn: &mut StagingSession,
    index: usize,
    result: Result<EnumerationStats, ParallelEnumError>,
) -> PartitionResult {
    match result {
        Ok(stats) => {
            let counts = EnumerationCounts {
                file_count: stats.file_count,
                dir_count: stats.dir_count,
                total_size: stats.total_size,
            };
            match StagingRepo::complete_enum(conn, counts) {
                Ok(()) => PartitionResult::completed(index, counts),
                Err(error) => failed_partition(conn, index, error.into()),
            }
        }
        Err(error) => failed_partition(conn, index, error),
    }
}

fn failed_partition(
    conn: &mut StagingSession,
    index: usize,
    error: ParallelEnumError,
) -> PartitionResult {
    if matches!(
        source_kernel::resources::ResourceError::find(&error),
        Some(source_kernel::resources::ResourceError::Busy)
    ) {
        tracing::debug!(
            partition_index = index,
            reason = "resource_busy",
            "Partition enumeration deferred"
        );
        if let Err(error) = staging::set_staging_meta(conn, "status", "waiting_resources") {
            return PartitionResult::failed(index, error.into());
        }
        return PartitionResult::failed(index, error);
    }
    tracing::warn!(partition_index = index, error = %error, "Partition enumeration failed");
    let _ = staging::set_staging_meta(conn, "status", "failed");

    PartitionResult::failed(index, error)
}

#[cfg(test)]
#[path = "../../tests/unit/parallel_enum/partition_work.rs"]
mod tests;
