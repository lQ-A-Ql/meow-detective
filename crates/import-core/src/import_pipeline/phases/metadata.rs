use crate::staging;
use evidence_access::datasource_service;

pub(super) fn complete_metadata_partitions(
    manifest: &mut staging::StagingManifest,
    candidates: &[datasource_service::ImageFilesystemCandidate],
) {
    let index_map = datasource_service::assign_effective_partition_indices(candidates);
    let metadata = candidates
        .iter()
        .enumerate()
        .filter_map(|(ordinal, candidate)| {
            use datasource_service::ImageFilesystemKind;
            matches!(
                candidate.kind,
                ImageFilesystemKind::BitLocker | ImageFilesystemKind::LvmPool
            )
            .then(|| datasource_service::effective_partition_index(candidate, ordinal, &index_map))
        })
        .collect::<std::collections::HashSet<_>>();
    for partition in manifest
        .partitions
        .iter_mut()
        .filter(|entry| metadata.contains(&entry.index))
    {
        partition.status = staging::PartitionStatus::Done;
        partition.output = staging::PartitionOutput::Metadata;
        partition.file_count = 0;
        partition.dir_count = 0;
        partition.total_size = 0;
        partition.last_path = None;
        partition.completed_at = Some(chrono::Utc::now().to_rfc3339());
        partition.error = None;
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/import_pipeline/phases/metadata.rs"]
mod tests;
