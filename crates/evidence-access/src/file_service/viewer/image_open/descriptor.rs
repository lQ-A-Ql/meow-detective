use std::path::Path;

use evidence_core::EvidenceReader;
use source_kernel::partition_probe::ImageFilesystemKind;

use crate::file_service::{
    open_block_filesystem, open_candidate_block_reader,
    viewer::{
        descriptor_image_path_candidates, exact_partition_candidate,
        open_first_image_path_seekable, PreviewDescriptor, PreviewPartitionCandidate,
        PreviewReadContext, RangeContentReader,
    },
    FileServiceError,
};

use super::ntfs::open_ntfs_descriptor_file;

pub(crate) fn open_descriptor_image_file<F>(
    descriptor: &PreviewDescriptor,
    mut open_reader: F,
) -> Result<RangeContentReader, FileServiceError>
where
    F: FnMut(
        &Path,
        Option<&source_kernel::partition_probe::LvmPhysicalVolumeSource>,
    ) -> std::io::Result<Box<dyn EvidenceReader>>,
{
    let candidate = exact_partition_candidate(descriptor)?;
    let (reader, offset) = open_candidate_block_reader(
        Path::new(&descriptor.source_path),
        candidate,
        &mut open_reader,
    )?;
    open_candidate_file(
        reader,
        offset,
        candidate.filesystem_kind,
        descriptor,
        candidate,
    )
}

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
    open_candidate_file(reader, offset, filesystem_kind, descriptor, candidate)
}

fn open_candidate_file(
    reader: Box<dyn EvidenceReader>,
    offset: u64,
    kind: ImageFilesystemKind,
    descriptor: &PreviewDescriptor,
    candidate: &PreviewPartitionCandidate,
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
    let filesystem = open_block_filesystem(kind, reader, offset, candidate.length)?;
    open_first_image_path_seekable(filesystem, &paths, descriptor.size)
        .map_err(FileServiceError::Io)
}
