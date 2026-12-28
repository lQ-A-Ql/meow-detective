use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
#[cfg(feature = "android")]
use evidence_access::structure_access as inspection;
use evidence_access::structure_access::open_e01_reader;
use evidence_core::{EvidenceReader, RawImageReader};
use persistence_source::staging::{EnumerationCheckpoint, StagingRepo};

use crate::staging;
use evidence_access::{datasource_service, file_service};

use crate::import_pipeline::context::ImportJobContext;
use crate::import_pipeline::partition::{
    format_partition_record_root_name, format_partition_root_name, partition_status_label,
};
use crate::import_pipeline::profile::{elapsed_ms, emit_phase_profile};

pub(super) fn seed_manifest_if_needed(
    ctx: &mut ImportJobContext<'_>,
    data_source: &domain::DataSource,
    manifest: &mut staging::StagingManifest,
    candidates: &mut Vec<datasource_service::ImageFilesystemCandidate>,
) -> Result<ProbeSeedOutcome, CatalogBuildError> {
    if !manifest.partitions.is_empty() {
        return Ok(ProbeSeedOutcome::Filesystem);
    }
    let started = std::time::Instant::now();
    let mut probe = super::super::profile::measure_optional(
        ctx.profiler.as_ref(),
        domain::import::benchmark::ImportBenchmarkPhase::Probe,
        || probe_image(ctx),
    )?;
    expand_local_lvm(ctx, &mut probe);
    report_probe(ctx, data_source, "probe", &probe, started.elapsed());
    if is_exclusively_bluestore_probe(&probe) {
        reject_multiple_bluestore_volumes(&probe)?;
        crate::import_pipeline::ceph::persist_bluestore_probe(ctx, data_source, &probe)?;
        return Ok(ProbeSeedOutcome::CephBlueStoreMetadata);
    }
    persist_probe(ctx, data_source, &probe, manifest)?;
    if shared_member_only(ctx, &probe) {
        return Ok(ProbeSeedOutcome::SharedStorageMember);
    }
    *candidates = probe.candidates;
    Ok(ProbeSeedOutcome::Filesystem)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProbeSeedOutcome {
    Filesystem,
    CephBlueStoreMetadata,
    SharedStorageMember,
}

pub(super) fn refresh_partition_statuses(
    case_root: &std::path::Path,
    data_source_id: &str,
    manifest: &mut staging::StagingManifest,
) -> Result<(), CatalogBuildError> {
    for partition in &mut manifest.partitions {
        refresh_partition_status(case_root, data_source_id, partition)?;
    }
    manifest.save(case_root).map_err(CatalogBuildError::from)
}

pub(super) fn load_resume_candidates(
    ctx: &mut ImportJobContext<'_>,
    data_source: &domain::DataSource,
    candidates: &mut Vec<datasource_service::ImageFilesystemCandidate>,
) -> Result<(), CatalogBuildError> {
    if !candidates.is_empty() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let mut probe = super::super::profile::measure_optional(
        ctx.profiler.as_ref(),
        domain::import::benchmark::ImportBenchmarkPhase::Probe,
        || probe_image(ctx),
    )?;
    expand_local_lvm(ctx, &mut probe);
    if is_exclusively_bluestore_probe(&probe) {
        return Err(CatalogBuildError::ProbeChanged);
    }
    if ctx.initial_catalog {
        super::super::mirror_partition_data_for_import(
            ctx,
            &data_source.id.0,
            &probe.partitions,
            probe.gpt_disk_guid.as_deref(),
        )?;
        seed_placeholder_roots(ctx.source_connection()?, data_source, &probe)?;
    } else {
        repair_resumed_partition_metadata(ctx, data_source, &probe)?;
    }
    report_probe(ctx, data_source, "probe-resume", &probe, started.elapsed());
    *candidates = probe.candidates;
    Ok(())
}

fn probe_image(
    ctx: &ImportJobContext<'_>,
) -> Result<datasource_service::ImageFilesystemProbe, CatalogBuildError> {
    if let Some(plan) = &ctx.import_config.collection_plan {
        let member = ctx
            .import_config
            .import_set
            .as_ref()
            .ok_or(CatalogBuildError::CollectionMemberMissing)?;
        return plan
            .member_probe(
                member.member_index as usize,
                &ctx.import_config.source_path,
                &ctx.import_config.kind,
            )
            .map_err(CatalogBuildError::from);
    }
    if let Some(probe) = &ctx.import_config.prepared_probe {
        return Ok(probe.clone());
    }
    if let Some(runtime) = &ctx.runtime {
        let mut reader = runtime
            .open_reader_with_cancel(ctx.options.cancel_token, ctx.options.deadline_unix_ms)?;
        return datasource_service::detect_image_filesystem(&mut reader)
            .map_err(CatalogBuildError::from);
    }
    let path = &ctx.import_config.source_path;
    let mut reader: Box<dyn EvidenceReader> = match ctx.import_config.kind {
        domain::DataSourceKind::E01 => open_e01_reader(path)?,
        domain::DataSourceKind::Raw => Box::new(RawImageReader::open(path)?),
        domain::DataSourceKind::LocalDisk => Box::new(evidence_core::LocalDiskReader::open(path)?),
        #[cfg(feature = "android")]
        domain::DataSourceKind::AndroidSparse => inspection::open_sparse_reader(path)?,
        #[cfg(not(feature = "android"))]
        domain::DataSourceKind::AndroidSparse => {
            return Err(CatalogBuildError::UnsupportedSourceKind)
        }
        domain::DataSourceKind::LogicalDirectory | domain::DataSourceKind::LogicalArchive => {
            return Err(CatalogBuildError::UnsupportedSourceKind)
        }
        domain::DataSourceKind::CephRbd
        | domain::DataSourceKind::CephFs
        | domain::DataSourceKind::MdRaid
        | domain::DataSourceKind::LvmLogicalVolume
        | domain::DataSourceKind::BtrfsPool
        | domain::DataSourceKind::NestedRange => {
            return Err(CatalogBuildError::UnsupportedSourceKind)
        }
    };
    datasource_service::detect_image_filesystem(&mut reader).map_err(CatalogBuildError::from)
}

fn expand_local_lvm(
    ctx: &ImportJobContext<'_>,
    probe: &mut datasource_service::ImageFilesystemProbe,
) {
    if ctx.import_config.collection_plan.is_none() && ctx.import_config.prepared_probe.is_none() {
        datasource_service::expand_lvm_pool_candidates(
            probe,
            &ctx.import_config.source_path,
            &ctx.import_config.kind,
        );
    }
}

fn shared_member_only(
    ctx: &ImportJobContext<'_>,
    probe: &datasource_service::ImageFilesystemProbe,
) -> bool {
    probe.candidates.is_empty()
        && probe.unsupported_volumes.is_empty()
        && ctx.import_config.collection_plan.is_some()
}

pub(crate) fn is_exclusively_bluestore_probe(
    probe: &datasource_service::ImageFilesystemProbe,
) -> bool {
    probe.is_exclusively_bluestore_probe()
}

fn reject_multiple_bluestore_volumes(
    probe: &datasource_service::ImageFilesystemProbe,
) -> Result<(), CatalogBuildError> {
    let volume_count = probe
        .unsupported_volumes
        .iter()
        .filter(|volume| volume.kind == datasource_service::UnsupportedImageKind::CephBlueStore)
        .count();
    if volume_count <= 1 {
        return Ok(());
    }
    Err(datasource_service::DataSourceError::UnsupportedCephBlueStoreLayout { volume_count }.into())
}

fn report_probe(
    ctx: &ImportJobContext<'_>,
    data_source: &domain::DataSource,
    phase: &str,
    probe: &datasource_service::ImageFilesystemProbe,
    elapsed: std::time::Duration,
) {
    let elapsed_ms = elapsed_ms(elapsed);
    let rss_mb = source_kernel::resources::current_rss_mb();
    let detail = if phase == "probe" {
        format!(
            "Probe complete: phase={phase} elapsedMs={elapsed_ms} partitions={} candidates={} rssMb={rss_mb}",
            probe.partitions.len(),
            probe.candidates.len()
        )
    } else {
        format!(
            "Probe complete: phase={phase} elapsedMs={elapsed_ms} candidates={} rssMb={rss_mb}",
            probe.candidates.len()
        )
    };
    emit_phase_profile(
        ctx,
        Some(&data_source.id),
        if phase == "probe" { 28 } else { 30 },
        detail,
        (
            domain::import::ImportPhase::Probe,
            domain::import::ImportPhaseState::Completed,
        ),
        crate::import_pipeline::profile::phase_metrics(Some(elapsed_ms), rss_mb),
        Vec::new(),
    );
}

fn persist_probe(
    ctx: &ImportJobContext<'_>,
    data_source: &domain::DataSource,
    probe: &datasource_service::ImageFilesystemProbe,
    manifest: &mut staging::StagingManifest,
) -> Result<(), CatalogBuildError> {
    let source_conn = ctx.source_connection()?;
    super::super::mirror_partition_data_for_import(
        ctx,
        &data_source.id.0,
        &probe.partitions,
        probe.gpt_disk_guid.as_deref(),
    )?;
    seed_placeholder_roots(source_conn, data_source, probe)?;
    seed_manifest_entries(manifest, &probe.candidates);
    manifest
        .save(ctx.case_root)
        .map_err(CatalogBuildError::from)
}

fn seed_placeholder_roots(
    source_conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    data_source: &domain::DataSource,
    probe: &datasource_service::ImageFilesystemProbe,
) -> Result<(), CatalogBuildError> {
    let index_map = datasource_service::assign_effective_partition_indices(&probe.candidates);
    let candidate_names = probe
        .candidates
        .iter()
        .enumerate()
        .map(|(ordinal, candidate)| {
            let index =
                datasource_service::effective_partition_index(candidate, ordinal, &index_map);
            (index, format_partition_root_name(candidate))
        })
        .collect::<std::collections::HashMap<_, _>>();

    for partition in &probe.partitions {
        if partition.status == datasource_service::PartitionStatus::Expanded {
            continue;
        }
        let root_name = candidate_names
            .get(&partition.index)
            .cloned()
            .unwrap_or_else(|| format_partition_record_root_name(partition));
        file_service::insert_partition_placeholder_root(
            source_conn,
            &data_source.id,
            partition.index,
            &root_name,
            partition_status_label(partition),
        )?;
    }
    Ok(())
}

fn seed_manifest_entries(
    manifest: &mut staging::StagingManifest,
    candidates: &[datasource_service::ImageFilesystemCandidate],
) {
    let index_map = datasource_service::assign_effective_partition_indices(candidates);
    manifest.ranges = candidates.iter().map(|c| (c.offset, c.length)).collect();
    manifest
        .partitions
        .extend(candidates.iter().enumerate().map(|(ordinal, candidate)| {
            let index =
                datasource_service::effective_partition_index(candidate, ordinal, &index_map);
            staging::PartitionEntry {
                index,
                name: format_partition_root_name(candidate),
                fs_kind: format!("{:?}", candidate.kind),
                output: staging::PartitionOutput::Staged,
                status: staging::PartitionStatus::Pending,
                file_count: 0,
                dir_count: 0,
                total_size: 0,
                last_path: None,
                completed_at: None,
                error: None,
            }
        }));
}

pub(super) fn classify_partitions(
    kind: &domain::DataSourceKind,
    manifest: &mut staging::StagingManifest,
    candidates: &[datasource_service::ImageFilesystemCandidate],
) -> Result<(), CatalogBuildError> {
    let indices = datasource_service::assign_effective_partition_indices(candidates);
    if manifest.partitions.len() != candidates.len()
        || manifest
            .ranges
            .iter()
            .copied()
            .ne(candidates.iter().map(|c| (c.offset, c.length)))
    {
        return Err(CatalogBuildError::ProbeChanged);
    }
    for (ordinal, (partition, candidate)) in
        manifest.partitions.iter_mut().zip(candidates).enumerate()
    {
        if datasource_service::effective_partition_index(candidate, ordinal, &indices)
            != partition.index
            || !partition
                .fs_kind
                .eq_ignore_ascii_case(&format!("{:?}", candidate.kind))
        {
            return Err(CatalogBuildError::ProbeChanged);
        }
        partition.file_count = 0;
        partition.dir_count = 0;
        partition.total_size = 0;
        partition.status = staging::PartitionStatus::Pending;
        partition.error = None;
        partition.completed_at = None;
        partition.output = if crate::parallel_enum::NtfsPartitionPlan::eligible(kind, candidate) {
            staging::PartitionOutput::Direct {
                merged_rows: 0,
                directory_index_failures: 0,
            }
        } else {
            staging::PartitionOutput::Staged
        };
    }
    Ok(())
}

fn refresh_partition_status(
    case_root: &std::path::Path,
    data_source_id: &str,
    partition: &mut staging::PartitionEntry,
) -> Result<(), CatalogBuildError> {
    if !matches!(partition.output, staging::PartitionOutput::Staged) {
        return Ok(());
    }
    let path = staging::staging_db_path(case_root, data_source_id, partition.index);
    if !path.try_exists()? {
        partition.status = staging::PartitionStatus::Pending;
        return Ok(());
    }
    let connection = staging::open_partition_staging(case_root, data_source_id, partition.index)?;
    match StagingRepo::enumeration_checkpoint(&connection)? {
        EnumerationCheckpoint::Done(counts) => {
            partition.status = staging::PartitionStatus::Done;
            partition.file_count = counts.file_count;
            partition.dir_count = counts.dir_count;
            partition.total_size = counts.total_size;
            partition.error = None;
        }
        EnumerationCheckpoint::Failed => partition.status = staging::PartitionStatus::Failed,
        EnumerationCheckpoint::Incomplete => partition.status = staging::PartitionStatus::Pending,
    }
    Ok(())
}

fn repair_resumed_partition_metadata(
    ctx: &ImportJobContext<'_>,
    data_source: &domain::DataSource,
    probe: &datasource_service::ImageFilesystemProbe,
) -> Result<(), CatalogBuildError> {
    let source_conn = ctx.source_connection()?;
    super::super::mirror_partition_data_for_import(
        ctx,
        &data_source.id.0,
        &probe.partitions,
        probe.gpt_disk_guid.as_deref(),
    )?;
    for partition in &probe.partitions {
        if partition.status == datasource_service::PartitionStatus::Expanded {
            file_service::remove_partition_placeholder_root(
                source_conn,
                &data_source.id,
                partition.index,
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/import_pipeline/phases/probe.rs"]
mod tests;
