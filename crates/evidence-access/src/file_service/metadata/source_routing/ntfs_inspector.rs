//! NTFS technical inspector use case.

use std::path::Path;
use std::sync::Arc;

use domain::CaseId;
use fs_ntfs::{NtfsReader, NtfsTechnicalFile};
use persistence_sqlite::CaseReadAccess;

use crate::file_service::{
    metadata::source_routing::open_source_for_file_id,
    viewer::{descriptor_for_file_with_cache, PreviewReadContext},
    FileServiceError, SourceReadContext,
};

pub fn inspect_ntfs_file_for_case(
    bitlocker_runtime: &Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>,
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<NtfsTechnicalFile, FileServiceError> {
    let (global, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    let scope =
        super::shared::catalog_scope(case_conn, case_root, case_id, &global.data_source_id)?;
    let context = SourceReadContext::new_bound(&source_conn, case_conn, case_root, scope)?
        .with_bitlocker_runtime(bitlocker_runtime.clone());
    inspect_ntfs_for_context(context, &global.local_id.0)
}

pub fn inspect_ntfs_for_context(
    mut context: SourceReadContext<'_>,
    file_id: &str,
) -> Result<NtfsTechnicalFile, FileServiceError> {
    let file_id = domain::FileEntryId(file_id.into());
    let descriptor = descriptor_for_file_with_cache(&mut context, &file_id)?;
    let candidate = descriptor.partition_candidates.first().ok_or_else(|| {
        FileServiceError::Unsupported(
            "NTFS inspection requires an image-backed NTFS file".to_string(),
        )
    })?;
    if candidate.filesystem_kind != crate::datasource_service::ImageFilesystemKind::Ntfs {
        return Err(FileServiceError::Unsupported(
            "file is not stored on an NTFS partition".to_string(),
        ));
    }
    let (reader, offset, filesystem) =
        context.open_candidate_block_reader(&descriptor, candidate)?;
    if filesystem != crate::datasource_service::ImageFilesystemKind::Ntfs {
        return Err(FileServiceError::Unsupported(
            "routed partition is not NTFS".to_string(),
        ));
    }
    let ntfs = NtfsReader::open(reader, offset).map_err(FileServiceError::Io)?;
    let inode = parse_mft_inode(&file_id.0, candidate.partition_index)?;
    ntfs.inspect_file_by_inode(inode)
        .map_err(FileServiceError::Io)
}

fn parse_mft_inode(value: &str, partition_index: usize) -> Result<u64, FileServiceError> {
    let mut parts = value.split(':');
    if parts.next() != Some("mft") {
        return Err(FileServiceError::Unsupported(
            "file is not an NTFS MFT entry".to_string(),
        ));
    }
    let numbers = parts.collect::<Vec<_>>();
    let inode = match numbers.as_slice() {
        [record] => *record,
        [partition, record] if partition.parse::<usize>().ok() == Some(partition_index) => *record,
        _ => {
            return Err(FileServiceError::security(
                "MFT file identifier does not match the routed partition",
            ))
        }
    };
    inode
        .parse::<u64>()
        .map_err(|_| FileServiceError::security("MFT file identifier is invalid".to_string()))
}
