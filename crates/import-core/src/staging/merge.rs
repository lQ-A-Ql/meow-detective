use super::error::StagingError;
use super::partition_root::PartitionMergeStats;
use super::schema::{open_partition_staging, staging_db_path, PartitionStatus, StagingManifest};
use super::writer::get_staging_meta;
use persistence_source::{staging::StagingReadAccess, SourceWriteSession};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StagingMergeStats {
    pub staging_rows: u64,
    pub merged_rows: u64,
    pub ignored_rows: u64,
}

impl StagingMergeStats {
    fn add(&mut self, other: PartitionMergeStats) {
        self.staging_rows += other.staging_rows;
        self.merged_rows += other.merged_rows;
        self.ignored_rows += other.ignored_rows;
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn finish_enumeration(
    main_conn: &mut SourceWriteSession,
    case_root: &Path,
    data_source_id: &str,
    manifest: &StagingManifest,
    source: &persistence_source::runtime::ReadWriteSourceStorageHandle,
    progress_cb: Option<&dyn Fn(usize, usize)>,
    cancel_token: Option<&AtomicBool>,
    deadline_unix_ms: Option<u64>,
    mut catalog: persistence_source::staging::CatalogMerge,
    profiler: Option<&crate::import_pipeline::ImportProfiler>,
) -> Result<StagingMergeStats, StagingError> {
    let token = AtomicBool::new(false);
    let cancel = cancel_token.unwrap_or(&token);
    check_active(cancel, deadline_unix_ms)?;
    let mut stats = StagingMergeStats::default();
    let mut merged_partitions = Vec::new();
    let total = manifest.partitions.len();
    main_conn.with_deferred_tx(|transaction| {
        for (position, partition) in manifest.partitions.iter().enumerate() {
            check_active(cancel, deadline_unix_ms)?;
            if let super::PartitionOutput::Direct { merged_rows, .. } = partition.output {
                if partition.status == PartitionStatus::Running {
                    stats.merged_rows += merged_rows;
                }
                report_progress(progress_cb, position + 1, total);
                continue;
            }
            if partition.status != PartitionStatus::Done
                || !matches!(partition.output, super::PartitionOutput::Staged)
            {
                report_progress(progress_cb, position + 1, total);
                continue;
            }
            if !staging_db_path(case_root, data_source_id, partition.index).try_exists()? {
                return Err(StagingError::InvalidState(
                    "missing completed partition".into(),
                ));
            }

            let started = Instant::now();
            let staging_conn = open_partition_staging(case_root, data_source_id, partition.index)?;
            if partition_already_merged(&staging_conn, partition.index, &manifest.build_id)? {
                report_progress(progress_cb, position + 1, total);
                continue;
            }
            let partition_stats = crate::import_pipeline::profile::measure_optional(
                profiler,
                domain::import::benchmark::ImportBenchmarkPhase::StagingMerge,
                || {
                    super::partition_root::merge_partition(
                        &mut catalog,
                        &staging_conn,
                        partition,
                        cancel,
                    )
                },
            )?;
            log_enum_merge(partition.index, partition_stats, started.elapsed());
            stats.add(partition_stats);
            merged_partitions.push(partition.index);
            report_progress(progress_cb, position + 1, total);
        }

        check_active(cancel, deadline_unix_ms)?;
        crate::import_pipeline::profile::measure_optional(
            profiler,
            domain::import::benchmark::ImportBenchmarkPhase::CatalogWriteFinish,
            || catalog.finish(cancel),
        )?;
        evidence_access::datasource_service::mirror_catalog_records_from_connection_with_control(
            transaction,
            source,
            data_source_id,
            cancel,
            deadline_unix_ms,
        )?;
        source.persist(persistence_source::store::PersistMode::SyncAll)?;
        crate::import_pipeline::mark_catalog_projection_seeded(source, data_source_id)?;
        check_active(cancel, deadline_unix_ms)?;
        Ok::<_, StagingError>(())
    })?;

    for partition_index in merged_partitions {
        check_active(cancel, deadline_unix_ms)?;
        let conn = open_partition_staging(case_root, data_source_id, partition_index)?;
        super::set_staging_meta(&conn, "merged", &manifest.build_id)?;
    }

    Ok(stats)
}

pub(crate) fn catalog_merge(
    source: &(impl persistence_source::SourceWriteAccess + ?Sized),
    source_id: &str,
) -> persistence_sqlite::DbResult<persistence_source::staging::CatalogMerge> {
    use source_kernel::resources::{current_pool, ResourceError, Resources};
    let pool = current_pool();
    Ok(
        persistence_source::staging::CatalogMerge::new(source, source_id)?.with_input_reservation(
            move |bytes| {
                pool.try_acquire(
                    Resources {
                        bytes: bytes as u64,
                        ..Default::default()
                    },
                    None,
                )
                .map(|hold| Some(Box::new(hold) as Box<dyn Send + Sync>))
                .map_err(ResourceError::into_io)
            },
        ),
    )
}

fn check_active(cancel: &AtomicBool, deadline_unix_ms: Option<u64>) -> Result<(), StagingError> {
    evidence_core::reader::check_read_control(cancel, deadline_unix_ms).map_err(|error| {
        if error.kind() == std::io::ErrorKind::Interrupted {
            StagingError::Cancelled
        } else {
            StagingError::Io(error)
        }
    })
}

fn partition_already_merged(
    conn: &impl StagingReadAccess,
    partition_index: usize,
    generation: &str,
) -> Result<bool, StagingError> {
    get_staging_meta(conn, "merged")
        .map(|value| value.as_deref() == Some(generation))
        .map_err(|error| {
            StagingError::Other(format!(
                "Read staging merge state {partition_index}: {error}"
            ))
        })
}

fn report_progress(progress_cb: Option<&dyn Fn(usize, usize)>, completed: usize, total: usize) {
    if let Some(callback) = progress_cb {
        callback(completed, total);
    }
}

fn log_enum_merge(index: usize, stats: PartitionMergeStats, elapsed: Duration) {
    tracing::info!(
        "Enum staging merge profile: partition={} stagingRows={} mergedRows={} ignoredRows={} elapsedMs={} rowsPerSec={}",
        index,
        stats.staging_rows,
        stats.merged_rows,
        stats.ignored_rows,
        elapsed.as_millis(),
        rows_per_sec(stats.merged_rows, elapsed)
    );
}

fn rows_per_sec(rows: u64, duration: Duration) -> u64 {
    let seconds = duration.as_secs_f64();
    if seconds <= 0.0 {
        rows
    } else {
        (rows as f64 / seconds).round() as u64
    }
}
