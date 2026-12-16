use std::path::Path;

use persistence_source::repositories::file_repo::FileRepo;
use persistence_source::SourceReadAccess;

use crate::file_service::{
    viewer::{PreviewDescriptor, PreviewPartitionCandidate},
    FileServiceError,
};

use super::common::{read_descriptor_range, read_entry_range, record_failure, ReaderFactory};

pub(crate) fn try_read_exfat_image_range_for_descriptor(
    descriptor: &PreviewDescriptor,
    offset: u64,
    length: usize,
    reasons: &mut Vec<String>,
) -> Result<Option<Vec<u8>>, FileServiceError> {
    read_descriptor_range(descriptor, offset, length, reasons, read_candidates)
}

pub(crate) fn try_read_exfat_image_range_for_entry(
    conn: &(impl SourceReadAccess + ?Sized),
    repo: &FileRepo<'_, impl persistence_source::SourceAccessMode>,
    entry: &domain::FileEntry,
    offset: u64,
    length: usize,
) -> Result<Option<Vec<u8>>, FileServiceError> {
    read_entry_range(conn, repo, entry, offset, length, read_candidates)
}

fn read_candidates(
    source_path: &Path,
    candidates: &[PreviewPartitionCandidate],
    paths: &[String],
    offset: u64,
    length: usize,
    open_reader: &mut ReaderFactory<'_>,
    reasons: &mut Vec<String>,
) -> Result<Option<Vec<u8>>, FileServiceError> {
    let mut lvm_cache = crate::lvm::LvmPoolRequestCache::new();
    for candidate in candidates {
        if candidate.filesystem_kind != crate::datasource_service::ImageFilesystemKind::Exfat {
            continue;
        }
        let (reader, fs_offset) = crate::file_service::open_candidate_block_reader_with_lvm_cache(
            source_path,
            candidate,
            open_reader,
            &mut lvm_cache,
        )?;
        let fs = super::open_filesystem_reader(candidate, reader, fs_offset)?;
        for path in paths {
            match fs.read_file_range(path, offset, length) {
                Ok(bytes) => return Ok(Some(bytes)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => record_failure(
                    reasons,
                    format!(
                        "exFAT partition {} @{} path '{}' range read failed: {}",
                        candidate.partition_index, candidate.offset, path, error
                    ),
                    "Descriptor exFAT range read failed for path candidate",
                ),
                Err(error) => return Err(FileServiceError::Io(error)),
            }
        }
    }
    Ok(None)
}
