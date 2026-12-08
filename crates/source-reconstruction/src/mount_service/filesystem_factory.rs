use std::io;
use std::path::Path;

use domain::DataSourceKind;
use evidence_core::FileSystemReader;

use evidence_access::file_service::{
    open_candidate_block_reader_with_lvm_cache, open_host_evidence_reader,
    preview_partition_candidate_from_record,
};
use evidence_access::lvm::LvmPoolRequestCache;

use super::MountServiceError;

pub(crate) fn open_partition_filesystem(
    scope: &source_kernel::source_runtime::read_scope::SourceReadScope,
    source_path: &Path,
    source_kind: &DataSourceKind,
    case_id: &str,
    partition: &evidence_access::partition_query_service::PartitionRecord,
) -> Result<Box<dyn FileSystemReader + Send>, MountServiceError> {
    let candidate = preview_partition_candidate_from_record(partition)
        .map_err(|error| MountServiceError::Reader(error.to_string()))?;
    let mut lvm_cache = LvmPoolRequestCache::new();
    let mut open_reader =
        |path: &Path,
         member: Option<&evidence_access::datasource_service::LvmPhysicalVolumeSource>| {
            let kind = match member {
                Some(member) => member.source_kind.as_ref().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "LVM member source kind is missing",
                    )
                })?,
                None => source_kind,
            };
            let reader = open_host_evidence_reader(&kind.to_string(), path, case_id)
                .map_err(|error| io::Error::other(error.to_string()))?;
            scope.wrap_for_bounded_read(reader)
        };
    let (reader, offset) = open_candidate_block_reader_with_lvm_cache(
        source_path,
        &candidate,
        &mut open_reader,
        &mut lvm_cache,
    )
    .map_err(|error| MountServiceError::Reader(error.to_string()))?;
    evidence_access::file_service::open_block_filesystem(
        candidate.filesystem_kind,
        reader,
        offset,
        candidate.length,
    )
    .map_err(|error| MountServiceError::Reader(error.to_string()))
}

#[cfg(test)]
#[path = "../../tests/unit/mount_service/filesystem_factory.rs"]
mod tests;
