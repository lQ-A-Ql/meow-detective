use std::io::Read;

use domain::evidence_io::{FileRange, FileRangeRequest};
use domain::{FileEntry, FileEntryId};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_source::SourceReadAccess;

use crate::file_service::{
    viewer::{
        descriptor_for_file_with_cache, descriptor_image_path_candidates,
        exact_partition_candidate, format_image_range_error, mft_file_locator_from_entry_id,
        read_bounded, read_seekable_range, try_read_bitlocker_ntfs_range_for_descriptor,
        try_read_exfat_image_range_for_descriptor, try_read_exfat_image_range_for_entry,
        try_read_fat_image_range_for_descriptor, try_read_fat_image_range_for_entry,
        try_read_linux_image_range_for_descriptor, try_read_linux_image_range_for_entry,
        try_read_ntfs_image_range_for_descriptor, try_read_ntfs_image_range_for_entry,
        validate_readable_file_entry, PreviewDescriptor, PreviewReadContext, RangeContentReader,
        FILE_HANDLE_PREFIX,
    },
    FileServiceError,
};

use super::content::{
    open_file_content_for_descriptor_with_context, open_file_content_for_entry,
    open_range_content_for_descriptor_with_context, open_range_content_for_entry,
};

pub fn read_file_range_for_case<C>(
    context: C,
    request: &FileRangeRequest,
) -> Result<FileRange, FileServiceError>
where
    C: PreviewReadContext,
{
    let mut request = request.clone();
    request.validate()?;
    let file_id = file_id_from_handle(&request.handle_id)?;
    let bytes = read_file_bytes_for_case(
        context,
        &FileEntryId(file_id.to_string()),
        request.offset,
        request.length,
    )?;
    Ok(FileRange {
        offset: request.offset,
        bytes_read: bytes.len() as u32,
        eof: bytes.len() < request.length as usize,
        raw_bytes: bytes,
    })
}

pub fn open_file_content_by_id<C>(
    mut context: C,
    file_id: &FileEntryId,
) -> Result<Box<dyn Read>, FileServiceError>
where
    C: PreviewReadContext,
{
    context.validate_read_scope()?;
    if context.case_id().is_empty() {
        let connection = context.conn();
        let repo = FileRepo::new(&connection);
        let entry = repo
            .find_by_id(file_id)?
            .ok_or_else(|| FileServiceError::not_found("File not found"))?;
        return open_file_content_for_entry(&context.conn(), &repo, &entry);
    }
    let descriptor = descriptor_for_file_with_cache(&mut context, file_id)?;
    let reader = open_file_content_for_descriptor_with_context(&mut context, &descriptor)?;
    context.wrap_content_reader(reader)
}

pub fn read_file_bytes_for_case<C>(
    mut context: C,
    file_id: &FileEntryId,
    offset: u64,
    length: u32,
) -> Result<Vec<u8>, FileServiceError>
where
    C: PreviewReadContext,
{
    context.validate_read_scope()?;
    let mut bytes = read_file_bytes_inner(&mut context, file_id, offset, length)?;
    if let Err(error) = context.validate_read_scope() {
        bytes.fill(0);
        return Err(error);
    }
    Ok(bytes)
}

fn read_file_bytes_inner<C>(
    mut context: C,
    file_id: &FileEntryId,
    offset: u64,
    length: u32,
) -> Result<Vec<u8>, FileServiceError>
where
    C: PreviewReadContext,
{
    if context.case_id().is_empty() {
        let connection = context.conn();
        let repo = FileRepo::new(&connection);
        let entry = repo
            .find_by_id(file_id)?
            .ok_or_else(|| FileServiceError::not_found("File not found"))?;
        if !catalog_size_allows_offset(&entry.id.0, offset, entry.size) {
            return Err(FileServiceError::other("Read offset exceeds file size"));
        }
        return read_file_bytes_for_entry(&context.conn(), &repo, &entry, offset, length);
    }
    let descriptor = descriptor_for_file_with_cache(&mut context, file_id)?;
    if !catalog_size_allows_offset(&descriptor.file_id, offset, Some(descriptor.size)) {
        return Err(FileServiceError::other("Read offset exceeds file size"));
    }
    read_file_bytes_for_descriptor_with_context(&mut context, &descriptor, offset, length)
}

pub(crate) fn catalog_size_allows_offset(
    file_id: &str,
    offset: u64,
    catalog_size: Option<u64>,
) -> bool {
    mft_file_locator_from_entry_id(file_id).is_some()
        || catalog_size.is_none_or(|size| offset <= size)
}

fn read_file_bytes_for_entry(
    conn: &(impl SourceReadAccess + ?Sized),
    repo: &FileRepo<'_, impl persistence_source::SourceAccessMode>,
    entry: &FileEntry,
    offset: u64,
    length: u32,
) -> Result<Vec<u8>, FileServiceError> {
    validate_readable_file_entry(conn, entry)?;
    let length = clamp_range_length(length);
    if let Some(bytes) = try_read_ntfs_image_range_for_entry(conn, repo, entry, offset, length)? {
        return Ok(bytes);
    }
    if let Some(bytes) = try_read_fat_image_range_for_entry(conn, repo, entry, offset, length)? {
        return Ok(bytes);
    }
    if let Some(bytes) = try_read_exfat_image_range_for_entry(conn, repo, entry, offset, length)? {
        return Ok(bytes);
    }
    if let Some(bytes) = try_read_linux_image_range_for_entry(conn, repo, entry, offset, length)? {
        return Ok(bytes);
    }
    read_from_range_reader(
        open_range_content_for_entry(conn, repo, entry)?,
        offset,
        length,
    )
}

pub(crate) fn read_file_bytes_for_descriptor_with_context<C>(
    context: &mut C,
    descriptor: &PreviewDescriptor,
    offset: u64,
    length: u32,
) -> Result<Vec<u8>, FileServiceError>
where
    C: PreviewReadContext,
{
    let length = clamp_range_length(length);
    if context.requires_bound_reads() {
        return open_range_content_for_descriptor_with_context(context, descriptor)
            .and_then(|reader| read_from_range_reader(reader, offset, length));
    }
    if descriptor.source_kind == "ceph_fs" {
        return context
            .read_cephfs_range(descriptor, offset, length)?
            .ok_or_else(|| {
                FileServiceError::security(
                    "CephFS range read requires a source-bound preview context",
                )
            });
    }
    if descriptor.source_kind == "ceph_rbd" {
        return read_ceph_rbd_descriptor_range(context, descriptor, offset, length);
    }
    if descriptor.source_kind == "nested_range" {
        return open_range_content_for_descriptor_with_context(context, descriptor)
            .and_then(|reader| read_from_range_reader(reader, offset, length));
    }
    if matches!(
        descriptor.source_kind.as_str(),
        "e01" | "raw" | "local_disk"
    ) {
        let candidate = exact_partition_candidate(descriptor)?;
        if context.is_bitlocker_candidate(candidate)? {
            if let Some(bytes) = try_read_bitlocker_ntfs_range_for_descriptor(
                context, descriptor, candidate, offset, length,
            )? {
                return Ok(bytes);
            }
            return open_range_content_for_descriptor_with_context(context, descriptor)
                .and_then(|reader| read_from_range_reader(reader, offset, length));
        }
    }
    let mut reasons = Vec::new();
    if let Some(bytes) =
        try_read_ntfs_image_range_for_descriptor(descriptor, offset, length, &mut reasons)?
    {
        return Ok(bytes);
    }
    if let Some(bytes) =
        try_read_fat_image_range_for_descriptor(descriptor, offset, length, &mut reasons)?
    {
        return Ok(bytes);
    }
    if let Some(bytes) =
        try_read_exfat_image_range_for_descriptor(descriptor, offset, length, &mut reasons)?
    {
        return Ok(bytes);
    }
    if let Some(bytes) =
        try_read_linux_image_range_for_descriptor(descriptor, offset, length, &mut reasons)?
    {
        return Ok(bytes);
    }
    match open_range_content_for_descriptor_with_context(context, descriptor) {
        Ok(reader) => read_from_range_reader(reader, offset, length),
        Err(error) if reasons.is_empty() => Err(error),
        Err(error) => Err(FileServiceError::other(format_image_range_error(
            &descriptor.path,
            &reasons,
            Some(&error.to_string()),
        ))),
    }
}

fn read_ceph_rbd_descriptor_range<C>(
    context: &mut C,
    descriptor: &PreviewDescriptor,
    offset: u64,
    length: usize,
) -> Result<Vec<u8>, FileServiceError>
where
    C: PreviewReadContext,
{
    let mut reasons = Vec::new();
    if let Some(bytes) =
        try_read_ceph_rbd_descriptor_range(context, descriptor, offset, length, &mut reasons)?
    {
        return Ok(bytes);
    }
    if reasons.is_empty() {
        reasons.push("no supported filesystem partition candidate was available".to_string());
    }
    Err(FileServiceError::other(format_image_range_error(
        &descriptor.path,
        &reasons,
        None,
    )))
}

fn try_read_ceph_rbd_descriptor_range<C>(
    context: &mut C,
    descriptor: &PreviewDescriptor,
    offset: u64,
    length: usize,
    _reasons: &mut Vec<String>,
) -> Result<Option<Vec<u8>>, FileServiceError>
where
    C: PreviewReadContext,
{
    let paths = descriptor_image_path_candidates(descriptor);
    let candidate = exact_partition_candidate(descriptor)?;
    let (reader, fs_offset, kind) = context.open_candidate_block_reader(descriptor, candidate)?;
    let filesystem =
        crate::file_service::open_block_filesystem(kind, reader, fs_offset, candidate.length)?;
    let reader = crate::file_service::viewer::open_first_image_path_seekable(
        filesystem,
        &paths,
        descriptor.size,
    )?;
    read_from_range_reader(reader, offset, length).map(Some)
}

fn read_from_range_reader(
    reader: RangeContentReader,
    offset: u64,
    length: usize,
) -> Result<Vec<u8>, FileServiceError> {
    match reader {
        RangeContentReader::Seekable(mut reader) => {
            read_seekable_range(reader.as_mut(), offset, length)
        }
        RangeContentReader::Streaming(mut reader) => {
            crate::file_service::viewer::skip_reader_bytes(reader.as_mut(), offset)?;
            read_bounded(reader.as_mut(), length)
        }
    }
}

fn clamp_range_length(length: u32) -> usize {
    (length as usize).min(infrastructure::constants::MAX_RANGE_LENGTH)
}

pub(crate) fn file_id_from_handle(handle_id: &str) -> Result<&str, FileServiceError> {
    handle_id
        .strip_prefix(FILE_HANDLE_PREFIX)
        .filter(|file_id| !file_id.is_empty())
        .ok_or_else(|| FileServiceError::invalid_input("Invalid file handle"))
}
