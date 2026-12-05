use super::error::StagingError;
use super::partition_root::{merge_partition_into_main, PartitionMergeStats};
use super::schema::{
    enum_staging_db_path, open_partition_staging, PartitionStatus, StagingManifest,
};
use super::writer::{get_staging_meta, set_staging_meta};
use rusqlite::Connection;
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

pub fn merge_all_staging_to_main(
    main_conn: &Connection,
    case_root: &Path,
    data_source_id: &str,
    manifest: &StagingManifest,
    progress_cb: Option<&dyn Fn(usize, usize)>,
) -> Result<u64, StagingError> {
    merge_all_staging_to_main_with_stats(
        main_conn,
        case_root,
        data_source_id,
        manifest,
        progress_cb,
    )
    .map(|stats| stats.merged_rows)
}

pub fn merge_all_staging_to_main_with_stats(
    main_conn: &Connection,
    case_root: &Path,
    data_source_id: &str,
    manifest: &StagingManifest,
    progress_cb: Option<&dyn Fn(usize, usize)>,
) -> Result<StagingMergeStats, StagingError> {
    merge_all_staging_to_main_with_cancel(
        main_conn,
        case_root,
        data_source_id,
        manifest,
        progress_cb,
        None,
        None,
    )
}

pub fn merge_all_staging_to_main_with_cancel(
    main_conn: &Connection,
    case_root: &Path,
    data_source_id: &str,
    manifest: &StagingManifest,
    progress_cb: Option<&dyn Fn(usize, usize)>,
    cancel_token: Option<&AtomicBool>,
    deadline_unix_ms: Option<u64>,
) -> Result<StagingMergeStats, StagingError> {
    let token = AtomicBool::new(false);
    let cancel = cancel_token.unwrap_or(&token);
    let mut stats = StagingMergeStats::default();
    let total = manifest.partitions.len();

    for (position, partition) in manifest.partitions.iter().enumerate() {
        check_active(cancel, deadline_unix_ms)?;
        if partition.status != PartitionStatus::Done {
            continue;
        }
        if !enum_staging_db_path(case_root, data_source_id, partition.index).exists() {
            continue;
        }
        let started = Instant::now();
        let staging_conn = open_partition_staging(case_root, data_source_id, partition.index)
            .map_err(|error| {
                StagingError::Other(format!("Open staging DB {}: {error}", partition.index))
            })?;
        if partition_already_merged(&staging_conn, partition.index)? {
            report_progress(progress_cb, position + 1, total);
            continue;
        }
        let partition_stats =
            merge_partition_into_main(main_conn, &staging_conn, data_source_id, partition)?;
        log_enum_merge(partition.index, partition_stats, started.elapsed());
        set_staging_meta(&staging_conn, "merged", "true").map_err(|error| {
            StagingError::Other(format!(
                "Mark staging DB {} merged: {error}",
                partition.index
            ))
        })?;
        stats.add(partition_stats);
        report_progress(progress_cb, position + 1, total);
    }

    Ok(stats)
}

#[allow(clippy::too_many_arguments)]
pub fn merge_all_staging_to_main_with_catalog(
    main_conn: &Connection,
    case_root: &Path,
    data_source_id: &str,
    manifest: &StagingManifest,
    source: &source_kernel::storage_runtime::ReadWriteSourceStorageHandle,
    progress_cb: Option<&dyn Fn(usize, usize)>,
    cancel_token: Option<&AtomicBool>,
    deadline_unix_ms: Option<u64>,
) -> Result<StagingMergeStats, StagingError> {
    let token = AtomicBool::new(false);
    let cancel = cancel_token.unwrap_or(&token);
    persistence_source::detail::require_source_store(main_conn)
        .map_err(|error| StagingError::Other(format!("Open native source storage: {error}")))?;
    let mut stats = StagingMergeStats::default();
    let mut merged_partitions = Vec::new();
    let total = manifest.partitions.len();
    let transaction = main_conn.unchecked_transaction().map_err(|error| {
        StagingError::Other(format!("Begin catalog merge transaction: {error}"))
    })?;

    for (position, partition) in manifest.partitions.iter().enumerate() {
        check_active(cancel, deadline_unix_ms)?;
        if partition.status != PartitionStatus::Done
            || !enum_staging_db_path(case_root, data_source_id, partition.index).exists()
        {
            report_progress(progress_cb, position + 1, total);
            continue;
        }

        let started = Instant::now();
        let staging_conn = open_partition_staging(case_root, data_source_id, partition.index)
            .map_err(|error| {
                StagingError::Other(format!("Open staging DB {}: {error}", partition.index))
            })?;
        if partition_already_merged(&staging_conn, partition.index)? {
            report_progress(progress_cb, position + 1, total);
            continue;
        }
        let partition_stats = super::partition_root::merge_partition_into_main_in_transaction(
            &transaction,
            &staging_conn,
            data_source_id,
            partition,
        )?;
        log_enum_merge(partition.index, partition_stats, started.elapsed());
        stats.add(partition_stats);
        merged_partitions.push(partition.index);
        report_progress(progress_cb, position + 1, total);
    }

    evidence_access::catalog_projection::mirror_catalog_records_from_connection_with_control(
        &transaction,
        source,
        data_source_id,
        cancel,
        deadline_unix_ms,
    )?;
    source
        .persist(persistence_source::fjall::PersistMode::SyncAll)
        .map_err(|error| StagingError::Other(format!("Persist Fjall Catalog: {error}")))?;
    crate::import_pipeline::mark_catalog_projection_seeded(source, data_source_id)
        .map_err(|error| StagingError::Other(format!("Mark Fjall Catalog seeded: {error}")))?;
    check_active(cancel, deadline_unix_ms)?;
    transaction.commit().map_err(|error| {
        StagingError::Other(format!("Commit SQLite Catalog projection: {error}"))
    })?;

    for partition_index in merged_partitions {
        check_active(cancel, deadline_unix_ms)?;
        let staging_conn = persistence_sqlite::connection::open_database(
            &enum_staging_db_path(case_root, data_source_id, partition_index),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .map_err(|error| {
            StagingError::Other(format!("Open staging DB {partition_index}: {error}"))
        })?;
        set_staging_meta(&staging_conn, "merged", "true").map_err(|error| {
            StagingError::Other(format!("Mark staging DB {partition_index} merged: {error}"))
        })?;
    }

    Ok(stats)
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
    conn: &Connection,
    partition_index: usize,
) -> Result<bool, StagingError> {
    get_staging_meta(conn, "merged")
        .map(|value| value.as_deref() == Some("true"))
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
