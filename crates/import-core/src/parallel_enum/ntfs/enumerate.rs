use super::super::batch_sink::{prepare_mft_insert, EnumerationStats};
use super::super::error::ParallelEnumError;
use super::super::partition_work::PartitionWork;
use super::mft_scan::{self, prepare_mft_scan};
use super::parallel_scan::collect_batches;
use super::path_reconstruction::MftCatalog;
use super::validation::validate_mft_staging_shape;
use super::writer::{stage_batches, MFT_WRITER_BATCH_RECORDS};
use crate::import_pipeline::profile::{Counters, PhaseRecorder};
use crate::staging;
use std::sync::atomic::AtomicBool;
use transport::dto::import_benchmark::{
    ImportBenchmarkPhaseDto as Phase, ImportBenchmarkStateDto as State,
};

pub(in crate::parallel_enum) fn enumerate_ntfs_mft_to_staging(
    conn: &rusqlite::Connection,
    partition: &PartitionWork,
    data_source_id: &str,
    cancel_token: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    progress_cb: Option<&dyn Fn(u64, u64)>,
    profile: &mut PhaseRecorder,
) -> Result<EnumerationStats, ParallelEnumError> {
    ParallelEnumError::check_active(cancel_token, deadline_unix_ms)?;
    let mut scan = prepare_mft_scan(partition, profile, cancel_token)?;
    enumerate_scan(
        &mut EnumerationContext {
            conn,
            data_source_id,
            partition_index: partition.index,
            volume_offset: partition.volume_offset,
            factory: partition.reader_factory.as_deref(),
            workers: partition.mft_workers,
            cancel_token,
            deadline_unix_ms,
            progress_cb,
            profile,
        },
        &mut scan,
    )
}

#[allow(clippy::too_many_arguments)]
pub(in crate::parallel_enum) fn enumerate_ntfs_reader_to_staging(
    conn: &rusqlite::Connection,
    reader: Box<dyn evidence_core::EvidenceReader>,
    data_source_id: &str,
    partition_index: usize,
    volume_offset: u64,
    cancel_token: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    progress_cb: Option<&dyn Fn(u64, u64)>,
) -> Result<EnumerationStats, ParallelEnumError> {
    ParallelEnumError::check_active(cancel_token, deadline_unix_ms)?;
    let mut profile = PhaseRecorder::new(None, Some(partition_index));
    let mut scan = mft_scan::prepare_mft_scan_from_reader(reader, volume_offset, &mut profile)?;
    enumerate_scan(
        &mut EnumerationContext {
            conn,
            data_source_id,
            partition_index,
            volume_offset,
            factory: None,
            workers: 1,
            cancel_token,
            deadline_unix_ms,
            progress_cb,
            profile: &mut profile,
        },
        &mut scan,
    )
}

struct EnumerationContext<'a> {
    conn: &'a rusqlite::Connection,
    data_source_id: &'a str,
    partition_index: usize,
    volume_offset: u64,
    factory: Option<&'a dyn evidence_core::EvidenceReaderFactory>,
    workers: usize,
    cancel_token: &'a AtomicBool,
    deadline_unix_ms: Option<u64>,
    progress_cb: Option<&'a dyn Fn(u64, u64)>,
    profile: &'a mut PhaseRecorder,
}

fn enumerate_scan(
    ctx: &mut EnumerationContext<'_>,
    scan: &mut mft_scan::MftScan,
) -> Result<EnumerationStats, ParallelEnumError> {
    let total_records = scan.total_records();
    ctx.conn
        .execute_batch("BEGIN TRANSACTION")
        .map_err(ParallelEnumError::Db)?;
    let result = (|| {
        persistence_sqlite::repositories::ntfs_staging_repo::NtfsStagingRepo::reset_layout(
            ctx.conn,
        )?;
        ctx.conn.execute_batch("DELETE FROM file_entries")?;
        persistence_sqlite::repositories::ntfs_staging_repo::NtfsStagingRepo::begin(
            ctx.conn,
            ctx.data_source_id,
            ctx.partition_index,
        )?;
        let stats = scan_mft_transaction(ctx, scan)?;
        ParallelEnumError::check_active(ctx.cancel_token, ctx.deadline_unix_ms)?;
        Ok(stats)
    })();
    let stats = match result {
        Ok(stats) => {
            let commit = ctx
                .profile
                .measure(Phase::MftCommit, || ctx.conn.execute_batch("COMMIT"))
                .map_err(ParallelEnumError::Db);
            ctx.profile.count(
                Phase::MftCommit,
                Counters {
                    partition_commits: Some(u64::from(commit.is_ok())),
                    ..Default::default()
                },
            );
            if let Err(error) = commit {
                ctx.conn.execute_batch("ROLLBACK").ok();
                return Err(error);
            }
            ctx.profile.observe_wal(Phase::MftCommit, ctx.conn);
            stats
        }
        Err(error) => {
            ctx.conn.execute_batch("ROLLBACK").ok();
            return Err(error);
        }
    };
    staging::set_staging_meta(ctx.conn, "enum_strategy", "mft")?;
    staging::set_staging_meta(ctx.conn, "mft_records", &total_records.to_string())?;
    Ok(stats)
}

fn scan_mft_transaction(
    ctx: &mut EnumerationContext<'_>,
    scan: &mut mft_scan::MftScan,
) -> Result<EnumerationStats, ParallelEnumError> {
    let mut statement = prepare_mft_insert(ctx.conn)?;
    let mut catalog = MftCatalog::default();
    let scan_record_bytes = scan.record_size() as u64;
    collect_batches(
        scan,
        ctx.factory,
        ctx.workers,
        ctx.cancel_token,
        ctx.deadline_unix_ms,
        ctx.profile,
        |batch, profile| {
            if batch.logical_bytes != batch.scanned_records * scan_record_bytes {
                return Err(ParallelEnumError::MftParams(
                    "invalid MFT logical byte count".into(),
                ));
            }
            let written = profile.measure(Phase::MftStage, || {
                stage_batches(
                    &mut catalog,
                    &mut statement,
                    &batch.records,
                    MFT_WRITER_BATCH_RECORDS,
                    ctx.cancel_token,
                    ctx.deadline_unix_ms,
                )
            })?;
            profile.observe_wal(Phase::MftStage, ctx.conn);
            profile.count(
                Phase::MftStage,
                Counters {
                    staged: written.rows,
                    writer_batches: Some(written.batches),
                    writer_batch_max_records: Some(written.maximum_records),
                    read_chunk_records: Some(mft_scan::MFT_READ_CHUNK_RECORDS),
                    ..Default::default()
                },
            );
            if let Some(callback) = ctx.progress_cb {
                let stats = catalog.stats();
                callback(stats.file_count + stats.dir_count, stats.total_size);
            }
            Ok(())
        },
    )?;
    drop(statement);
    ParallelEnumError::check_active(ctx.cancel_token, ctx.deadline_unix_ms)?;
    scan.release_buffer();
    catalog.backfill_directory_indexes(
        ctx.conn,
        ctx.data_source_id,
        scan.take_reader()?,
        ctx.partition_index,
        ctx.volume_offset,
        ctx.profile,
        ctx.cancel_token,
        ctx.deadline_unix_ms,
    )?;
    materialize_catalog_paths(ctx, &mut catalog)?;
    let stats = catalog.stats();
    drop(catalog);
    ctx.profile.measure(Phase::MftValidate, || {
        validate_mft_staging_shape(ctx.conn, ctx.data_source_id, ctx.partition_index)
    })?;
    Ok(stats)
}

fn materialize_catalog_paths(
    ctx: &mut EnumerationContext<'_>,
    catalog: &mut MftCatalog,
) -> Result<(), ParallelEnumError> {
    let path_stats = ctx.profile.measure(Phase::MftPathResolve, || {
        catalog.update_staging_paths(
            ctx.conn,
            ctx.data_source_id,
            ctx.partition_index,
            ctx.cancel_token,
            ctx.deadline_unix_ms,
        )
    })?;
    ctx.profile.record_duration(
        Phase::MftPathCompute,
        Some(path_stats.compute_elapsed),
        State::Completed,
    );
    ctx.profile.record_duration(
        Phase::MftPathSql,
        Some(path_stats.sql_elapsed),
        State::Completed,
    );
    ctx.profile.count(
        Phase::MftPathSql,
        Counters {
            updated_main_rows: Some(path_stats.updated_main_rows),
            materialized_path_rows: Some(path_stats.materialized_rows),
            staging_logical_bytes: Some(path_stats.staging_logical_bytes),
            ..Default::default()
        },
    );
    ctx.profile.observe_wal(Phase::MftPathSql, ctx.conn);
    Ok(())
}
