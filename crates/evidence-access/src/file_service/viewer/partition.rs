//! Published partition identities used by source-scoped image previews.

use crate::file_service::{
    viewer::{PreviewDescriptor, PreviewPartitionCandidate},
    FileServiceError,
};
use crate::partition_query_service::PartitionQueryRepo;
use domain::FileEntry;
use persistence_source::SourceReadAccess;
use source_kernel::partition_probe::{ImageFilesystemKind, LvmLogicalVolumeIdentity};

pub(crate) fn published_partition_candidates(
    conn: &(impl SourceReadAccess + ?Sized),
    entry: &FileEntry,
    expected_partition_index: Option<usize>,
) -> Result<Vec<PreviewPartitionCandidate>, FileServiceError> {
    let partitions = PartitionQueryRepo::new(conn)
        .find_by_data_source(&entry.data_source_id.0)
        .map_err(|error| FileServiceError::other(format!("Failed to query partitions: {error}")))?;
    if partitions.is_empty() {
        return Err(FileServiceError::other(
            "Published partition metadata is missing",
        ));
    }
    if expected_partition_index.is_none() && !entry.path.contains('/') && !entry.path.contains('\\')
    {
        return Err(FileServiceError::other(format!(
            "Cannot resolve partition identity for '{}'",
            entry.path
        )));
    }
    let candidates = partitions
        .iter()
        .filter(|partition| {
            expected_partition_index.is_none_or(|index| partition.partition_index as usize == index)
                && is_previewable_partition_status(&partition.status)
        })
        .map(preview_partition_candidate_from_record)
        .collect::<Result<Vec<_>, _>>()?;
    if candidates.is_empty() {
        return Err(FileServiceError::other(
            "Published readable partition identity is missing",
        ));
    }
    if candidates.len() != 1 {
        return Err(FileServiceError::other(format!(
            "Image preview requires an exact partition index; found {} candidates",
            candidates.len()
        )));
    }
    Ok(candidates)
}

pub(crate) fn is_previewable_partition_status(status: &str) -> bool {
    matches!(
        status.to_ascii_lowercase().as_str(),
        "supported" | "queued" | "done" | "ready" | "encrypted_bitlocker"
    )
}

pub(crate) fn exact_partition_candidate(
    descriptor: &PreviewDescriptor,
) -> Result<&PreviewPartitionCandidate, FileServiceError> {
    let expected = descriptor.partition_index.ok_or_else(|| {
        FileServiceError::other(format!(
            "Image preview '{}' has no exact partition index",
            descriptor.path
        ))
    })?;
    let [candidate] = descriptor.partition_candidates.as_slice() else {
        return Err(FileServiceError::other(format!(
            "Image preview '{}' requires exactly one partition candidate, found {}",
            descriptor.path,
            descriptor.partition_candidates.len()
        )));
    };
    if candidate.partition_index != expected {
        return Err(FileServiceError::other(format!(
            "Image preview '{}' partition candidate {} does not match exact partition index {}",
            descriptor.path, candidate.partition_index, expected
        )));
    }
    if descriptor
        .filesystem_kind
        .as_deref()
        .map(str::parse::<ImageFilesystemKind>)
        .transpose()
        .map_err(|error| FileServiceError::Unsupported(error.to_string()))?
        .is_some_and(|kind| kind != candidate.filesystem_kind)
    {
        return Err(FileServiceError::other(format!(
            "Image preview '{}' filesystem candidate '{}' does not match descriptor '{}'",
            descriptor.path,
            candidate.filesystem_kind,
            descriptor.filesystem_kind.as_deref().unwrap_or_default()
        )));
    }
    Ok(candidate)
}

pub fn preview_partition_candidate_from_record(
    partition: &crate::partition_query_service::PartitionRecord,
) -> Result<PreviewPartitionCandidate, FileServiceError> {
    let filesystem_kind = partition
        .filesystem
        .as_deref()
        .ok_or_else(|| FileServiceError::invalid_input("Published filesystem type is missing"))?
        .parse()
        .map_err(|error: crate::datasource_service::DataSourceError| {
            FileServiceError::Unsupported(error.to_string())
        })?;
    Ok(PreviewPartitionCandidate {
        partition_index: partition.partition_index as usize,
        filesystem_kind,
        offset: partition.offset,
        length: (partition.length > 0).then_some(partition.length),
        lvm_identity: preview_lvm_identity_from_record(partition)?,
    })
}

fn preview_lvm_identity_from_record(
    partition: &crate::partition_query_service::PartitionRecord,
) -> Result<Option<LvmLogicalVolumeIdentity>, FileServiceError> {
    let Some(offsets_json) = partition.lvm_pv_offsets_json.as_deref() else {
        if partition.lvm_vg_uuid.is_some()
            || partition.lvm_vg_name.is_some()
            || partition.lvm_lv_uuid.is_some()
            || partition.lvm_lv_name.is_some()
        {
            return Err(FileServiceError::invalid_input(
                "Published LVM identity has no physical volume locations",
            ));
        }
        return Ok(None);
    };
    let pv_offsets = serde_json::from_str::<Vec<u64>>(offsets_json)
        .map_err(|error| FileServiceError::invalid_input(error.to_string()))?;
    let pv_sources = partition
        .lvm_pv_sources_json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|error| FileServiceError::invalid_input(error.to_string()))?
        .unwrap_or_default();
    let required = |value: &Option<String>| {
        value
            .as_ref()
            .filter(|value| !value.is_empty())
            .cloned()
            .ok_or_else(|| FileServiceError::invalid_input("Published LVM identity is incomplete"))
    };
    Ok(Some(LvmLogicalVolumeIdentity {
        vg_uuid: required(&partition.lvm_vg_uuid)?,
        vg_name: required(&partition.lvm_vg_name)?,
        lv_uuid: required(&partition.lvm_lv_uuid)?,
        lv_name: required(&partition.lvm_lv_name)?,
        pv_offsets,
        pv_sources,
    }))
}

#[cfg(test)]
#[path = "../../../tests/unit/file_service/partition.rs"]
mod tests;
