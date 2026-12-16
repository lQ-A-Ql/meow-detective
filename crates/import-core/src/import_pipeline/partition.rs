use std::path::Path;

use crate::import_pipeline::profile::{Counters, PhaseRecorder};
use crate::import_pipeline::ImportProfiler;
use crate::parallel_enum::{self, PartitionWork};
use domain::import::benchmark::{ImportBenchmarkPhase as Phase, ImportBenchmarkState as State};
use domain::DataSourceKind;
use evidence_access::datasource_service::{
    self, ImageFilesystemCandidate, ImageFilesystemKind, ImageFilesystemSource, PartitionStatus,
};
use evidence_core::FileSystemReader;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PartitionBuildError {
    #[error("No filesystem candidate matches partition {0}")]
    MissingCandidate(usize),
    #[error("Filesystem reader initialization failed")]
    Reader(#[source] std::io::Error),
}

pub(crate) fn build_partition_work_profiled(
    source_path: &Path,
    source_kind: &DataSourceKind,
    partition: &crate::staging::PartitionEntry,
    candidates: &[ImageFilesystemCandidate],
    profiler: Option<ImportProfiler>,
    reader_factory: Option<evidence_core::SharedReaderFactory>,
) -> Result<PartitionWork, PartitionBuildError> {
    let mut profile = PhaseRecorder::new(profiler, Some(partition.index));
    let started = profile.start();
    let work = build_partition_work_typed_with_factory(
        source_path,
        source_kind,
        partition.index,
        &partition.name,
        &partition.fs_kind,
        candidates,
        reader_factory,
    );
    profile.record(
        Phase::ReaderBuild,
        started,
        if work.is_ok() {
            State::Completed
        } else {
            State::Failed
        },
    );
    profile.count(
        Phase::ReaderBuild,
        Counters {
            builds: u64::from(work.as_ref().is_ok_and(|work| {
                matches!(
                    &work.strategy,
                    crate::parallel_enum::PartitionEnumStrategy::Generic(_)
                )
            })),
            ..Default::default()
        },
    );
    work
}

pub fn format_partition_root_name(
    candidate: &datasource_service::ImageFilesystemCandidate,
) -> String {
    let fs_label = candidate.kind.as_str();
    match candidate.partition_index {
        Some(index) => datasource_service::partition_display_name(
            index,
            fs_label,
            candidate.partition_name.as_deref(),
            None,
        ),
        None => {
            datasource_service::volume_display_name(fs_label, candidate.partition_name.as_deref())
        }
    }
}

pub fn format_partition_record_root_name(
    partition: &datasource_service::PartitionRecord,
) -> String {
    let name = partition.name.trim();
    if name.is_empty()
        || name.eq_ignore_ascii_case("unknown")
        || matches!(name, "/" | "\\" | "." | "..")
    {
        return datasource_service::partition_display_name(
            partition.index,
            &partition.kind_label,
            None,
            None,
        );
    }
    name.to_string()
}

pub fn format_partition_progress_detail(
    completed_partitions: u32,
    total_partitions: u32,
    partition_progress: u32,
    current_partition: &str,
    detail: &str,
) -> String {
    format!(
        "[partition-progress] {}|{}|{}|{}|{}",
        completed_partitions,
        total_partitions.max(1),
        partition_progress.min(100),
        current_partition,
        detail
    )
}

pub(crate) fn partition_status_label(status: PartitionStatus) -> &'static str {
    match status {
        PartitionStatus::Supported => "queued",
        PartitionStatus::Expanded => "redirected",
        PartitionStatus::EncryptedBitLocker => "locked",
        PartitionStatus::Unsupported => "unsupported",
    }
}

pub(crate) fn build_partition_work_typed_with_factory(
    source_path: &std::path::Path,
    source_kind: &domain::DataSourceKind,
    partition_index: usize,
    partition_name: &str,
    fs_kind: &str,
    candidates: &[datasource_service::ImageFilesystemCandidate],
    reader_factory: Option<evidence_core::SharedReaderFactory>,
) -> Result<parallel_enum::PartitionWork, PartitionBuildError> {
    let indices = datasource_service::assign_effective_partition_indices(candidates);
    let candidate = candidates
        .iter()
        .enumerate()
        .find(|(ordinal, candidate)| {
            datasource_service::effective_partition_index(candidate, *ordinal, &indices)
                == partition_index
        })
        .map(|(_, candidate)| candidate)
        .ok_or(PartitionBuildError::MissingCandidate(partition_index))?;
    let strategy = if fs_kind.eq_ignore_ascii_case("ntfs")
        && parallel_enum::NtfsPartitionPlan::eligible(source_kind, candidate)
    {
        parallel_enum::PartitionEnumStrategy::NtfsDeferred(parallel_enum::NtfsPartitionPlan {
            candidate: candidate.clone(),
        })
    } else if let Some(factory) = &reader_factory {
        let factory = std::sync::Arc::clone(factory);
        let candidate = candidate.clone();
        let path = source_path.to_path_buf();
        let kind = source_kind.clone();
        parallel_enum::PartitionEnumStrategy::Factory(std::sync::Arc::new(move || {
            open_candidate_filesystem(&path, &kind, &candidate, Some(factory.as_ref()))
                .map_err(persistence_sqlite::DbError::Io)
        }))
    } else {
        let filesystem = open_candidate_filesystem(
            source_path,
            source_kind,
            candidate,
            reader_factory.as_deref(),
        )
        .map_err(PartitionBuildError::Reader)?;
        parallel_enum::PartitionEnumStrategy::Generic(filesystem)
    };
    Ok(parallel_enum::PartitionWork {
        index: partition_index,
        name: partition_name.into(),
        fs_kind: fs_kind.into(),
        strategy,
        source_path: source_path.into(),
        source_kind: source_kind.clone(),
        volume_offset: candidate.offset,
        reader_factory,
        mft_workers: 1,
    })
}

fn open_candidate_filesystem(
    path: &std::path::Path,
    kind: &domain::DataSourceKind,
    candidate: &datasource_service::ImageFilesystemCandidate,
    factory: Option<&dyn evidence_core::EvidenceReaderFactory>,
) -> std::io::Result<Box<dyn FileSystemReader + Send>> {
    if matches!(
        candidate.kind,
        ImageFilesystemKind::LvmPool | ImageFilesystemKind::BitLocker
    ) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Filesystem candidate is not directly readable",
        ));
    }
    let (reader, offset) = if let Some(factory) = factory {
        (
            factory.open_reader()?,
            if candidate.source == ImageFilesystemSource::LvmLogicalVolume {
                0
            } else {
                candidate.offset
            },
        )
    } else {
        evidence_access::file_service::open_image_candidate(path, kind, candidate)?
    };
    evidence_access::file_service::open_block_filesystem(
        candidate.kind,
        reader,
        offset,
        candidate.length,
    )
    .map_err(std::io::Error::other)
}

#[cfg(test)]
#[path = "../../tests/unit/import_pipeline/partition/work.rs"]
mod tests;
