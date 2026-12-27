use crate::file_service::{
    viewer::{
        mft_file_locator_from_entry_id, PreviewDescriptor, PreviewPartitionCandidate,
        PreviewReadContext,
    },
    FileServiceError,
};

use super::common::{read_descriptor_range, record_failure, ReaderFactory};

pub(crate) fn try_read_ntfs_image_range_for_descriptor(
    context: &mut impl PreviewReadContext,
    descriptor: &PreviewDescriptor,
    offset: u64,
    length: usize,
    reasons: &mut Vec<String>,
) -> Result<Option<Vec<u8>>, FileServiceError> {
    read_descriptor_range(
        context,
        descriptor,
        offset,
        length,
        reasons,
        read_candidates,
    )
}

fn read_candidates(
    candidates: &[PreviewPartitionCandidate],
    paths: &[String],
    offset: u64,
    length: usize,
    open_reader: &mut ReaderFactory<'_>,
    reasons: &mut Vec<String>,
) -> Result<Option<Vec<u8>>, FileServiceError> {
    for candidate in candidates {
        if candidate.filesystem_kind != crate::datasource_service::ImageFilesystemKind::Ntfs {
            continue;
        }
        let (reader, fs_offset, _) = open_reader(candidate)?;
        let reader =
            evidence_core::PartitionWindowReader::new(reader, fs_offset, candidate.length)?;
        let fs = fs_ntfs::NtfsReader::open(Box::new(reader), 0)?;
        if let Some(bytes) = read_paths(&fs, candidate, paths, offset, length, reasons)? {
            return Ok(Some(bytes));
        }
    }
    Ok(None)
}

fn read_paths(
    fs: &fs_ntfs::NtfsReader,
    candidate: &PreviewPartitionCandidate,
    paths: &[String],
    offset: u64,
    length: usize,
    reasons: &mut Vec<String>,
) -> Result<Option<Vec<u8>>, FileServiceError> {
    if let Some((partition, inode)) = paths
        .iter()
        .find_map(|path| mft_file_locator_from_entry_id(path))
    {
        if partition != candidate.partition_index {
            return Err(FileServiceError::security(
                "MFT file identifier does not match the routed partition",
            ));
        }
        return fs
            .read_file_range_by_inode(inode, offset, length)
            .map(Some)
            .map_err(FileServiceError::Io);
    }
    for path in paths {
        match fs.read_file_range(path, offset, length) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => record_failure(
                reasons,
                format!(
                    "NTFS partition {} @{} path '{}' range read failed: {}",
                    candidate.partition_index, candidate.offset, path, error
                ),
                "Descriptor NTFS range read failed for path candidate",
            ),
            Err(error) => return Err(FileServiceError::Io(error)),
        }
    }
    Ok(None)
}
