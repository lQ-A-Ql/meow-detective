use crate::parallel_enum;
use evidence_access::datasource_service::{self, ImageFilesystemKind, ImageFilesystemSource};
use evidence_core::{EvidenceReader, FileSystemReader};

pub fn build_partition_work(
    source_path: &std::path::Path,
    source_kind: &domain::DataSourceKind,
    partition_index: usize,
    partition_name: &str,
    fs_kind: &str,
    candidates: &[datasource_service::ImageFilesystemCandidate],
) -> Result<parallel_enum::PartitionWork, super::PartitionBuildError> {
    build_partition_work_typed_with_factory(
        source_path,
        source_kind,
        partition_index,
        partition_name,
        fs_kind,
        candidates,
        None,
    )
}

pub(crate) fn build_partition_work_typed_with_factory(
    source_path: &std::path::Path,
    source_kind: &domain::DataSourceKind,
    partition_index: usize,
    partition_name: &str,
    fs_kind: &str,
    candidates: &[datasource_service::ImageFilesystemCandidate],
    reader_factory: Option<evidence_core::SharedReaderFactory>,
) -> Result<parallel_enum::PartitionWork, super::PartitionBuildError> {
    let indices = datasource_service::assign_effective_partition_indices(candidates);
    let candidate = candidates
        .iter()
        .enumerate()
        .find(|(ordinal, candidate)| {
            datasource_service::effective_partition_index(candidate, *ordinal, &indices)
                == partition_index
        })
        .map(|(_, candidate)| candidate)
        .ok_or(super::PartitionBuildError::MissingCandidate(
            partition_index,
        ))?;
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
                .map(|filesystem| filesystem as Box<dyn FileSystemReader>)
                .map_err(persistence_sqlite::DbError::Io)
        }))
    } else {
        let filesystem = open_candidate_filesystem(
            source_path,
            source_kind,
            candidate,
            reader_factory.as_deref(),
        )
        .map_err(super::PartitionBuildError::Reader)?;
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

pub(super) fn open_candidate_filesystem(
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
    evidence_access::file_service::open_filesystem_at_candidate(reader, candidate, offset)
        .map_err(std::io::Error::other)
}

pub fn open_candidate_reader(
    path: &std::path::Path,
    kind: &domain::DataSourceKind,
    candidate: &datasource_service::ImageFilesystemCandidate,
) -> Result<(Box<dyn EvidenceReader>, u64), String> {
    evidence_access::file_service::open_image_candidate(path, kind, candidate)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
#[path = "../../../tests/unit/import_pipeline/partition/work.rs"]
mod tests;
