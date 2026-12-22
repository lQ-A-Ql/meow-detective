use std::{sync::Arc, time::Instant};

use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;

use super::partition_factory::partition_factory;
use crate::staging;
use evidence_access::{datasource_service, file_service};

use super::{logical_enumeration::enumerate_logical_source, merge, metadata, probe};
use crate::import_pipeline::cancellation::{
    emit_import_cancellation_state, mark_import_cancelling, reject_cancelled_before_analysis,
};
use crate::import_pipeline::context::ImportJobContext;
use crate::import_pipeline::partition::build_partition_work_profiled;
use crate::import_pipeline::profile::{
    bytes_to_mb, elapsed_ms, emit_phase_profile, mb_per_sec, phase_metrics, rows_per_sec,
};

type PartitionWorkQueue = Vec<crate::parallel_enum::PartitionWork>;
type PartitionBuildFailures = Vec<(usize, String)>;

pub(crate) fn run_enumeration_phase(
    ctx: &mut ImportJobContext<'_>,
    data_source: &domain::DataSource,
) -> Result<file_service::EnumerationStats, CatalogBuildError> {
    let _budget = source_kernel::resources::pool_for(
        ctx.runtime.as_ref().map(|r| r.publication_lease()).as_ref(),
    )
    .try_acquire(
        source_kernel::resources::Resources {
            catalogs: 1,
            ..Default::default()
        },
        Some(ctx.options.cancel_token),
    )?;
    ctx.report_job_progress(25, "Enumerating filesystem...")?;
    let mut stats = match ctx.import_config.kind {
        domain::DataSourceKind::LogicalDirectory | domain::DataSourceKind::LogicalArchive => {
            enumerate_logical_source(ctx, data_source)?
        }
        domain::DataSourceKind::E01
        | domain::DataSourceKind::Raw
        | domain::DataSourceKind::LocalDisk
        | domain::DataSourceKind::NestedRange
        | domain::DataSourceKind::AndroidSparse => {
            enumerate_image_data_source_with_staging(ctx, data_source)?
        }
        domain::DataSourceKind::CephRbd
        | domain::DataSourceKind::CephFs
        | domain::DataSourceKind::MdRaid
        | domain::DataSourceKind::LvmLogicalVolume
        | domain::DataSourceKind::BtrfsPool => {
            return Err(CatalogBuildError::UnsupportedSourceKind);
        }
    };
    super::catalog_publication::finish_catalog(ctx, &mut stats)?;
    reject_cancelled_before_analysis(ctx, data_source)?;
    Ok(stats)
}
fn enumerate_image_data_source_with_staging(
    ctx: &mut ImportJobContext<'_>,
    data_source: &domain::DataSource,
) -> Result<file_service::EnumerationStats, CatalogBuildError> {
    let mut manifest = staging::StagingManifest::load(ctx.case_root, &data_source.id.0)?
        .unwrap_or_else(|| {
            staging::StagingManifest::create(
                &data_source.id.0,
                ctx.source_path,
                ctx.import_config.staging_kind().unwrap_or("Raw"),
            )
        });
    if manifest.source_path != ctx.source_path
        || manifest.source_kind != ctx.import_config.staging_kind().unwrap_or("Raw")
    {
        return Err(CatalogBuildError::SourceChanged);
    }
    manifest.generation = ctx.source_connection()?.generation_name()?;
    if ctx.initial_catalog {
        manifest.build_id = uuid::Uuid::new_v4().to_string();
    }
    manifest.attempt = ctx.job_id.0.clone();
    let mut candidates = Vec::new();
    let seed_outcome =
        probe::seed_manifest_if_needed(ctx, data_source, &mut manifest, &mut candidates)?;
    if seed_outcome == probe::ProbeSeedOutcome::SharedStorageMember {
        staging::cleanup_staging(ctx.case_root, &data_source.id.0);
        return Ok(file_service::EnumerationStats {
            file_count: 0,
            dir_count: 0,
            total_size: 0,
            warnings: Vec::new(),
            diagnostics: Vec::new(),
        });
    }
    if seed_outcome == probe::ProbeSeedOutcome::CephBlueStoreMetadata {
        ctx.content_kind =
            crate::import_pipeline::context::ImportContentKind::CephBlueStoreMetadata;
        staging::cleanup_staging(ctx.case_root, &data_source.id.0);
        return Ok(file_service::EnumerationStats {
            file_count: 0,
            dir_count: 0,
            total_size: 0,
            warnings: vec![
                "Ceph BlueStore metadata was inventoried; filesystem enumeration is not applicable"
                    .to_string(),
            ],
            diagnostics: Vec::new(),
        });
    }
    if manifest.partitions.is_empty() {
        return Err(CatalogBuildError::NoSupportedPartitions);
    }
    crate::import_pipeline::emit::emit_job_progress(
        ctx.event_sink(),
        &ctx.job_id.0,
        30,
        "Building filesystem readers...",
    );
    probe::load_resume_candidates(ctx, data_source, &mut candidates)?;
    probe::classify_partitions(&data_source.kind, &mut manifest, &candidates)?;
    metadata::complete_metadata_partitions(&mut manifest, &candidates);
    probe::refresh_partition_statuses(ctx.case_root, &data_source.id.0, &mut manifest)?;

    let (pending, failures) =
        build_pending_partition_work(ctx, data_source, &candidates, &mut manifest)?;
    if pending.is_empty() && !manifest.has_completed_staging() {
        return handle_no_pending_partitions(ctx, &manifest, failures);
    }
    super::super::runtime::validate_current(ctx.conn, ctx.runtime.as_deref())?;
    let mut catalog = staging::catalog_merge(ctx.source_connection()?, &data_source.id.0)?;
    if ctx.initial_catalog {
        catalog = catalog.initial_build();
    }
    if !pending.is_empty() {
        enumerate_pending_partitions(ctx, data_source, &mut manifest, pending, &mut catalog)?;
    }
    merge::merge_enumeration_results(ctx, data_source, &mut manifest, catalog)
}

fn build_pending_partition_work(
    ctx: &mut ImportJobContext<'_>,
    data_source: &domain::DataSource,
    candidates: &[datasource_service::ImageFilesystemCandidate],
    manifest: &mut staging::StagingManifest,
) -> Result<(PartitionWorkQueue, PartitionBuildFailures), CatalogBuildError> {
    let started = Instant::now();
    let mut pending = Vec::new();
    let mut failures = Vec::new();
    for partition in manifest
        .partitions
        .iter()
        .filter(|partition| partition.status != staging::PartitionStatus::Done)
    {
        ctx.check_active()?;
        let work = build_partition_work_profiled(
            &ctx.import_config.source_path,
            &ctx.import_config.kind,
            partition,
            candidates,
            ctx.profiler.clone(),
            partition_factory(ctx, candidates, partition.index)?,
        );
        match work {
            Ok(work) => pending.push(work),
            Err(crate::import_pipeline::partition::PartitionBuildError::Reader(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted
                ) =>
            {
                return Err(error.into());
            }
            Err(error) => {
                ctx.check_active()?;
                if let Some(resource) = source_kernel::resources::ResourceError::find(&error) {
                    return Err((*resource).into());
                }
                tracing::warn!(
                    partition_index = partition.index,
                    ?error,
                    "Partition preparation failed"
                );
                failures.push((
                    partition.index,
                    format!(
                        "Partition {} ({}): {error}",
                        partition.index, partition.name
                    ),
                ));
            }
        }
    }
    report_reader_build(ctx, data_source, started, pending.len(), failures.len());
    persist_build_failures(ctx, manifest, &failures)?;
    Ok((pending, failures))
}

fn persist_build_failures(
    ctx: &mut ImportJobContext<'_>,
    manifest: &mut staging::StagingManifest,
    failures: &[(usize, String)],
) -> Result<(), CatalogBuildError> {
    reject_cancelled_after_enumeration(ctx)?;
    if failures.is_empty() {
        return Ok(());
    }
    ctx.counts.add_warnings(failures.len());
    ctx.counts.add_failed(failures.len() as u32);
    for (index, error) in failures {
        tracing::warn!("{error}");
        if let Some(partition) = manifest
            .partitions
            .iter_mut()
            .find(|partition| partition.index == *index)
        {
            partition.status = staging::PartitionStatus::Failed;
            partition.error = Some(error.clone());
        }
    }
    manifest
        .save(ctx.case_root)
        .map_err(CatalogBuildError::from)
}

fn handle_no_pending_partitions(
    ctx: &mut ImportJobContext<'_>,
    manifest: &staging::StagingManifest,
    failures: PartitionBuildFailures,
) -> Result<file_service::EnumerationStats, CatalogBuildError> {
    let done_count = manifest
        .partitions
        .iter()
        .filter(|partition| partition.status == staging::PartitionStatus::Done)
        .count();
    if done_count == 0 && !failures.is_empty() {
        persist_outcome_counts(ctx)?;
        return Err(CatalogBuildError::NoEnumerablePartitions);
    }
    Ok(merge::manifest_stats(ctx.case_root, manifest))
}

fn enumerate_pending_partitions(
    ctx: &mut ImportJobContext<'_>,
    data_source: &domain::DataSource,
    manifest: &mut staging::StagingManifest,
    pending: PartitionWorkQueue,
    catalog: &mut persistence_source::staging::CatalogMerge,
) -> Result<(), CatalogBuildError> {
    let max_workers = crate::parallel_enum::resolve_worker_count(ctx.options.max_import_workers);
    let active_workers = crate::parallel_enum::effective_worker_count(&pending, max_workers);
    let started = Instant::now();
    let results =
        run_parallel_enumeration(ctx, data_source, manifest, pending, max_workers, catalog)?;
    for error in results.iter().filter_map(|result| result.error.as_ref()) {
        if let Some(error) = error.resource_or_control_error() {
            return Err(error);
        }
    }
    if ctx.cancel_requested() {
        mark_draining_enumeration(ctx);
    }
    report_enumeration_complete(
        ctx,
        data_source,
        &results,
        active_workers,
        started.elapsed(),
    );
    merge::apply_partition_results(manifest, &results);
    manifest.phase = staging::ImportPhase::Enumerating;
    manifest.save(ctx.case_root)?;
    validate_successful_results(ctx, &results, manifest)
}
fn run_parallel_enumeration(
    ctx: &ImportJobContext<'_>,
    data_source: &domain::DataSource,
    manifest: &staging::StagingManifest,
    pending: PartitionWorkQueue,
    max_workers: usize,
    catalog: &mut persistence_source::staging::CatalogMerge,
) -> Result<Vec<crate::parallel_enum::PartitionResult>, CatalogBuildError> {
    let total_partitions = manifest.partitions.len() as u32;
    crate::parallel_enum::enumerate_partitions_profiled(
        ctx.case_root,
        &data_source.id,
        pending,
        max_workers,
        Arc::clone(ctx.options.cancel_token),
        ctx.options.deadline_unix_ms,
        ctx.profiler.clone(),
        &|partition_index, percent, detail| {
            let overall = 25 + (percent * 35 / 100);
            crate::import_pipeline::emit::emit_job_progress(
                ctx.event_sink(),
                &ctx.job_id.0,
                overall.min(60),
                detail,
            );
            crate::import_pipeline::emit::emit_partition_progress(
                ctx.event_sink(),
                &ctx.job_id.0,
                &format!("Partition {partition_index}"),
                partition_index as u32,
                total_partitions,
                percent,
            );
        },
        &mut |result| {
            if let Some(prepared) = result.direct.take() {
                let partition = manifest
                    .partitions
                    .iter()
                    .find(|p| p.index == result.index)
                    .ok_or(crate::parallel_enum::ParallelEnumError::InvalidPlan)?;
                let mut recorder = crate::import_pipeline::profile::PhaseRecorder::new(
                    ctx.profiler.clone(),
                    Some(result.index),
                );
                result.merged_rows = recorder.measure(
                    domain::import::benchmark::ImportBenchmarkPhase::MftFjallIngest,
                    || {
                        prepared
                            .append(
                                catalog,
                                &data_source.id.0,
                                &partition.name,
                                ctx.options.cancel_token,
                                ctx.options.deadline_unix_ms,
                            )
                            .inspect_err(|error| {
                                tracing::error!(
                                    partition = result.index,
                                    ?error,
                                    "NTFS catalog write failed"
                                )
                            })
                    },
                )?;
            }
            Ok(())
        },
    )
    .map_err(CatalogBuildError::from)
}
fn validate_successful_results(
    ctx: &mut ImportJobContext<'_>,
    results: &[crate::parallel_enum::PartitionResult],
    manifest: &staging::StagingManifest,
) -> Result<(), CatalogBuildError> {
    reject_cancelled_after_enumeration(ctx)?;
    let failed = results
        .iter()
        .filter(|result| result.error.is_some())
        .count();
    ctx.counts.add_failed(failed as u32);
    if results.len() > failed || manifest.has_completed_staging() {
        return Ok(());
    }
    ctx.counts.add_warnings(failed);
    persist_outcome_counts(ctx)?;
    Err(CatalogBuildError::NoEnumerablePartitions)
}

fn report_reader_build(
    ctx: &ImportJobContext<'_>,
    data_source: &domain::DataSource,
    started: Instant,
    pending: usize,
    failures: usize,
) {
    let elapsed_ms = elapsed_ms(started.elapsed());
    let rss_mb = source_kernel::resources::current_rss_mb();
    emit_phase_profile(
        ctx,
        Some(&data_source.id),
        31,
        format!(
            "Reader build complete: phase=reader-build elapsedMs={elapsed_ms} pending={pending} failures={failures} rssMb={rss_mb}"
        ),
        (
            domain::import::ImportPhase::Probe,
            domain::import::ImportPhaseState::Completed,
        ),
        domain::import::ImportPhaseMetrics {
            failed: u32::try_from(failures).unwrap_or(u32::MAX),
            ..phase_metrics(Some(elapsed_ms), rss_mb)
        },
        Vec::new(),
    );
}

fn report_enumeration_complete(
    ctx: &ImportJobContext<'_>,
    data_source: &domain::DataSource,
    results: &[crate::parallel_enum::PartitionResult],
    workers: usize,
    elapsed: std::time::Duration,
) {
    let files: u64 = results.iter().map(|result| result.file_count).sum();
    let dirs: u64 = results.iter().map(|result| result.dir_count).sum();
    let bytes: u64 = results.iter().map(|result| result.total_size).sum();
    let rows = files + dirs;
    let elapsed_ms = elapsed_ms(elapsed);
    let rows_per_sec = rows_per_sec(rows, elapsed);
    let mb_per_sec = mb_per_sec(bytes, elapsed);
    let data_mb = bytes_to_mb(bytes);
    let rss_mb = source_kernel::resources::current_rss_mb();
    emit_phase_profile(
        ctx,
        Some(&data_source.id),
        60,
        format!(
            "Enumeration complete: phase=enumeration elapsedMs={elapsed_ms} rows={rows} rowsPerSec={rows_per_sec} dataMb={data_mb} mbPerSec={mb_per_sec} workers={workers} rssMb={rss_mb}"
        ),
        (
            domain::import::ImportPhase::Enumerate,
            domain::import::ImportPhaseState::Completed,
        ),
        domain::import::ImportPhaseMetrics {
            workers: u32::try_from(workers).unwrap_or(u32::MAX),
            rows_processed: rows,
            rows_per_sec: Some(rows_per_sec as f64),
            bytes_processed: bytes,
            mb_per_sec: Some(mb_per_sec as f64),
            ..phase_metrics(Some(elapsed_ms), rss_mb)
        },
        Vec::new(),
    );
}

fn reject_cancelled_after_enumeration(
    ctx: &mut ImportJobContext<'_>,
) -> Result<(), CatalogBuildError> {
    if !ctx.cancel_requested() {
        return ctx.check_active();
    }
    persistence_sqlite::repositories::JobRepo::new(&*ctx.conn).update_outcome_counts(
        ctx.job_id,
        ctx.counts.warning_count,
        ctx.counts.skipped_count.saturating_add(1),
        ctx.counts.failed_count,
        true,
    )?;
    emit_import_cancellation_state(
        ctx.event_sink(),
        ctx.job_id,
        domain::import::CancellationState::Acknowledged,
        false,
        "Import cancellation acknowledged after enumeration",
    );
    Err(CatalogBuildError::Cancelled)
}

fn mark_draining_enumeration(ctx: &ImportJobContext<'_>) {
    mark_import_cancelling(
        &persistence_sqlite::repositories::JobRepo::new(&*ctx.conn),
        ctx.job_id,
        "Cancellation acknowledged; draining enumeration workers",
    );
    emit_import_cancellation_state(
        ctx.event_sink(),
        ctx.job_id,
        domain::import::CancellationState::Draining,
        false,
        "Cancellation acknowledged; draining enumeration workers",
    );
}

fn persist_outcome_counts(ctx: &ImportJobContext<'_>) -> Result<(), CatalogBuildError> {
    persistence_sqlite::repositories::JobRepo::new(&*ctx.conn)
        .update_outcome_counts(
            ctx.job_id,
            ctx.counts.warning_count,
            ctx.counts.skipped_count,
            ctx.counts.failed_count,
            ctx.counts.is_partial(),
        )
        .map_err(CatalogBuildError::from)
}
