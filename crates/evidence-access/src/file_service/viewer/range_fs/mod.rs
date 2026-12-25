mod bitlocker;
mod common;
mod exfat;
mod fat;
mod linux;
mod ntfs;

pub(crate) use bitlocker::try_read_bitlocker_ntfs_range_for_descriptor;
pub(crate) use exfat::try_read_exfat_image_range_for_descriptor;
pub(crate) fn open_filesystem_reader(
    candidate: &super::PreviewPartitionCandidate,
    reader: Box<dyn evidence_core::EvidenceReader>,
    offset: u64,
) -> Result<Box<dyn evidence_core::FileSystemReader + Send>, crate::file_service::FileServiceError>
{
    open_filesystem_reader_with_scratch(candidate, reader, offset, None)
}

pub(crate) fn open_filesystem_reader_with_scratch(
    candidate: &super::PreviewPartitionCandidate,
    reader: Box<dyn evidence_core::EvidenceReader>,
    offset: u64,
    xfs_scratch: Option<crate::file_service::XfsScratchAllowance>,
) -> Result<Box<dyn evidence_core::FileSystemReader + Send>, crate::file_service::FileServiceError>
{
    crate::file_service::open_block_filesystem_with_scratch(
        candidate.filesystem_kind,
        reader,
        offset,
        candidate.length,
        xfs_scratch,
    )
}
pub(crate) use fat::try_read_fat_image_range_for_descriptor;
pub(crate) use linux::try_read_linux_image_range_for_descriptor;
pub(crate) use ntfs::try_read_ntfs_image_range_for_descriptor;
