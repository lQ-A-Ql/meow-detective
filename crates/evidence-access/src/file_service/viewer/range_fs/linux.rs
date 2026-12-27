use crate::file_service::{
    viewer::{
        is_linux_filesystem_kind, PreviewDescriptor, PreviewPartitionCandidate, PreviewReadContext,
    },
    FileServiceError,
};

use super::{
    common::{read_descriptor_range, record_failure, ReaderFactory},
    open_filesystem_reader,
};

pub(crate) fn try_read_linux_image_range_for_descriptor(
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
        if !is_linux_filesystem_kind(candidate.filesystem_kind) {
            continue;
        }
        let (reader, fs_offset, xfs_scratch) = open_reader(candidate)?;
        let fs = open_filesystem_reader(candidate, reader, fs_offset, xfs_scratch)?;
        for path in paths {
            match fs.read_file_range(path, offset, length) {
                Ok(bytes) => return Ok(Some(bytes)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => record_failure(
                    reasons,
                    format!(
                        "{} partition {} @{} path '{}' range read failed: {}",
                        candidate.filesystem_kind,
                        candidate.partition_index,
                        candidate.offset,
                        path,
                        error
                    ),
                    "Descriptor Linux range read failed for path candidate",
                ),
                Err(error) => return Err(FileServiceError::Io(error)),
            }
        }
    }
    Ok(None)
}
