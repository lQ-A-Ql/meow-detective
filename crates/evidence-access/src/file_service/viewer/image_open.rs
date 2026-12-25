use std::path::Path;

use domain::FileEntry;
use evidence_core::EvidenceReader;
use source_kernel::partition_probe::ImageFilesystemKind;

use crate::file_service::{
    open_block_filesystem_with_scratch,
    viewer::{
        descriptor_image_path_candidates, exact_partition_candidate,
        mft_file_locator_from_entry_id, open_first_image_path_seekable, PreviewDescriptor,
        PreviewPartitionCandidate, PreviewReadContext, RangeContentReader,
    },
    FileServiceError,
};

pub(crate) fn open_descriptor_image_file_with_context<C>(
    context: &mut C,
    descriptor: &PreviewDescriptor,
) -> Result<RangeContentReader, FileServiceError>
where
    C: PreviewReadContext,
{
    let candidate = exact_partition_candidate(descriptor)?;
    let (reader, offset, filesystem_kind) =
        context.open_candidate_block_reader(descriptor, candidate)?;
    let xfs_scratch = context.take_xfs_scratch_allowance();
    open_candidate_file(
        reader,
        offset,
        filesystem_kind,
        descriptor,
        candidate,
        xfs_scratch,
    )
}

fn open_candidate_file(
    reader: Box<dyn EvidenceReader>,
    offset: u64,
    kind: ImageFilesystemKind,
    descriptor: &PreviewDescriptor,
    candidate: &PreviewPartitionCandidate,
    xfs_scratch: Option<crate::file_service::XfsScratchAllowance>,
) -> Result<RangeContentReader, FileServiceError> {
    let paths = descriptor_image_path_candidates(descriptor);
    if kind == ImageFilesystemKind::Ntfs {
        let reader = evidence_core::PartitionWindowReader::new(reader, offset, candidate.length)?;
        return open_ntfs_descriptor_file(
            fs_ntfs::NtfsReader::open(Box::new(reader), 0)?,
            descriptor,
            candidate,
            &paths,
        );
    }
    let filesystem =
        open_block_filesystem_with_scratch(kind, reader, offset, candidate.length, xfs_scratch)?;
    open_first_image_path_seekable(filesystem, &paths, descriptor.size)
        .map_err(FileServiceError::Io)
}

pub(crate) fn open_lvm_volume_file_seekable(
    source_id: &str,
    source_path: &str,
    entry: &FileEntry,
    partition_index: Option<usize>,
) -> Result<Box<dyn evidence_core::ReadSeek>, FileServiceError> {
    let filesystem =
        crate::lvm::open_lvm_partition(source_id, Path::new(source_path), partition_index)?;
    let size = entry
        .size
        .ok_or_else(|| FileServiceError::other("LVM file size is missing"))?;
    crate::file_service::open_filesystem_range_file(filesystem, entry.path.clone(), size)
        .map_err(FileServiceError::Io)
}

pub(crate) fn open_mdraid_file_seekable(
    source_id: &str,
    source_path: &str,
    entry: &FileEntry,
    partition_index: Option<usize>,
) -> Result<Box<dyn evidence_core::ReadSeek>, FileServiceError> {
    let filesystem =
        crate::mdraid::open_mdraid_partition(source_id, Path::new(source_path), partition_index)?;
    let size = entry
        .size
        .ok_or_else(|| FileServiceError::other("MD file size is missing"))?;
    crate::file_service::open_filesystem_range_file(filesystem, entry.path.clone(), size)
        .map_err(FileServiceError::Io)
}

fn open_ntfs_descriptor_file(
    filesystem: fs_ntfs::NtfsReader,
    descriptor: &PreviewDescriptor,
    candidate: &PreviewPartitionCandidate,
    paths: &[String],
) -> Result<RangeContentReader, FileServiceError> {
    let Some(inode) = descriptor_inode(descriptor, candidate)? else {
        return open_first_image_path_seekable(Box::new(filesystem), paths, descriptor.size)
            .map_err(FileServiceError::Io);
    };
    if !filesystem.supports_file_stream_by_inode(inode)? {
        return open_first_image_path_seekable(Box::new(filesystem), paths, descriptor.size)
            .map_err(FileServiceError::Io);
    }
    let reader = filesystem.into_file_stream_by_inode(inode)?;
    Ok(RangeContentReader::Seekable(Box::new(reader)))
}

pub(crate) fn open_ntfs_descriptor_stream(
    filesystem: fs_ntfs::NtfsReader,
    descriptor: &PreviewDescriptor,
    candidate: &PreviewPartitionCandidate,
) -> Result<Option<fs_ntfs::NtfsFileReader>, FileServiceError> {
    let Some(inode) = descriptor_inode(descriptor, candidate)? else {
        return Ok(None);
    };
    if !filesystem.supports_file_stream_by_inode(inode)? {
        return Ok(None);
    }
    let reader = filesystem.into_file_stream_by_inode(inode)?;
    Ok(Some(reader))
}

fn descriptor_inode(
    descriptor: &PreviewDescriptor,
    candidate: &PreviewPartitionCandidate,
) -> Result<Option<u64>, FileServiceError> {
    let Some((partition_index, inode)) = mft_file_locator_from_entry_id(&descriptor.file_id) else {
        return Ok(None);
    };
    if partition_index != candidate.partition_index {
        return Err(FileServiceError::security(
            "MFT file identifier does not match the routed partition",
        ));
    }
    Ok(Some(inode))
}
