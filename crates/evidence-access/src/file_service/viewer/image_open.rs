use std::{io::Read, path::Path};

use domain::FileEntry;
use evidence_core::EvidenceReader;
use persistence_source::SourceReadAccess;
use source_kernel::partition_probe::ImageFilesystemKind;

use crate::{
    file_service::{
        open_block_filesystem, open_candidate_block_reader,
        viewer::{
            descriptor_image_path_candidates, entry_image_path_candidates,
            exact_partition_candidate, mft_file_locator_from_entry_id, open_e01_reader_cached,
            open_first_image_path, open_first_image_path_seekable,
            partition::{is_previewable_partition_status, preview_partition_candidate_from_record},
            PreviewDescriptor, PreviewPartitionCandidate, PreviewReadContext, RangeContentReader,
        },
        FileServiceError,
    },
    partition_query_service::PartitionQueryRepo,
};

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

pub(crate) fn open_e01_file(
    conn: &(impl SourceReadAccess + ?Sized),
    source_path: &str,
    entry: &FileEntry,
    expected_partition_index: Option<usize>,
) -> Result<Box<dyn Read>, FileServiceError> {
    open_e01_file_with_reader_factory(conn, source_path, entry, expected_partition_index, |path| {
        open_e01_reader_cached(path, "").map(|reader| Box::new(reader) as Box<dyn EvidenceReader>)
    })
}

pub(crate) fn open_e01_file_with_reader_factory<F>(
    conn: &(impl SourceReadAccess + ?Sized),
    source_path: &str,
    entry: &FileEntry,
    expected_partition_index: Option<usize>,
    mut open_reader: F,
) -> Result<Box<dyn Read>, FileServiceError>
where
    F: FnMut(&Path) -> std::io::Result<Box<dyn EvidenceReader>>,
{
    let partitions = PartitionQueryRepo::new(conn).find_by_data_source(&entry.data_source_id.0)?;
    let expected = expected_partition_index.ok_or_else(|| {
        FileServiceError::invalid_input("Image file access requires an exact partition index")
    })?;
    let partition = partitions
        .iter()
        .find(|partition| partition.partition_index as usize == expected)
        .ok_or_else(|| FileServiceError::not_found("Published partition was not found"))?;
    if !is_previewable_partition_status(&partition.status) {
        return Err(FileServiceError::Unsupported(
            "Published partition is not readable".into(),
        ));
    }
    let candidate = preview_partition_candidate_from_record(partition)?;
    let mut open_member =
        |path: &Path, member: Option<&source_kernel::partition_probe::LvmPhysicalVolumeSource>| {
            crate::file_service::viewer::io::open_declared_source_reader(
                path,
                member,
                "e01",
                &mut open_reader,
            )
        };
    let (reader, offset) =
        open_candidate_block_reader(Path::new(source_path), &candidate, &mut open_member)?;
    let filesystem =
        open_block_filesystem(candidate.filesystem_kind, reader, offset, candidate.length)?;
    open_first_image_path(filesystem.as_ref(), &entry_image_path_candidates(entry))
        .map_err(FileServiceError::Io)
}

pub(crate) fn open_lvm_volume_file(
    source_id: &str,
    source_path: &str,
    entry: &FileEntry,
    partition_index: Option<usize>,
) -> Result<Box<dyn Read>, FileServiceError> {
    open_lvm_volume_file_seekable(source_id, source_path, entry, partition_index)
        .map(|reader| reader as Box<dyn Read>)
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

pub(crate) fn open_mdraid_file(
    source_id: &str,
    source_path: &str,
    entry: &FileEntry,
    partition_index: Option<usize>,
) -> Result<Box<dyn Read>, FileServiceError> {
    open_mdraid_file_seekable(source_id, source_path, entry, partition_index)
        .map(|reader| reader as Box<dyn Read>)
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
