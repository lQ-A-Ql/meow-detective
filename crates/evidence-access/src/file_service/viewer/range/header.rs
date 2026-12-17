use crate::file_service::FileServiceError;
use domain::FileEntryId;
use persistence_source::SourceReadAccess;

use super::api::{read_file_bytes_for_case, read_file_bytes_for_descriptor_with_context};
use crate::file_service::viewer::{PreviewDescriptor, PreviewReadContext};

pub fn read_file_header_by_id(
    conn: &(impl SourceReadAccess + ?Sized),
    file_id: &FileEntryId,
    max_bytes: usize,
) -> Result<Vec<u8>, FileServiceError> {
    read_header_chunks(max_bytes, |offset, length| {
        read_file_bytes_for_case(conn, file_id, offset, length)
    })
}

pub(crate) fn read_file_header_with_context<C>(
    context: &mut C,
    file_id: &FileEntryId,
    max_bytes: usize,
) -> Result<Vec<u8>, FileServiceError>
where
    C: PreviewReadContext,
{
    read_header_chunks(max_bytes, |offset, length| {
        read_file_bytes_for_case(&mut *context, file_id, offset, length)
    })
}

pub(crate) fn read_file_header_for_descriptor_with_context<C>(
    context: &mut C,
    descriptor: &PreviewDescriptor,
    max_bytes: usize,
) -> Result<Vec<u8>, FileServiceError>
where
    C: PreviewReadContext,
{
    read_header_chunks(max_bytes, |offset, length| {
        read_file_bytes_for_descriptor_with_context(context, descriptor, offset, length)
    })
}

fn read_header_chunks(
    max_bytes: usize,
    mut read_chunk: impl FnMut(u64, u32) -> Result<Vec<u8>, FileServiceError>,
) -> Result<Vec<u8>, FileServiceError> {
    let mut bytes = Vec::with_capacity(max_bytes.min(infrastructure::constants::MAX_RANGE_LENGTH));
    let mut offset = 0u64;
    let mut remaining = max_bytes;
    while remaining > 0 {
        let chunk_len = remaining
            .min(infrastructure::constants::MAX_RANGE_LENGTH)
            .min(u32::MAX as usize) as u32;
        if chunk_len == 0 {
            break;
        }
        let chunk = match read_chunk(offset, chunk_len) {
            Ok(chunk) => chunk,
            Err(error) if error.is_read_offset_beyond_size() => break,
            Err(error) => return Err(error),
        };
        if chunk.is_empty() {
            break;
        }
        let is_short_read = chunk.len() < chunk_len as usize;
        offset = offset.saturating_add(chunk.len() as u64);
        remaining = remaining.saturating_sub(chunk.len());
        bytes.extend_from_slice(&chunk);
        if is_short_read {
            break;
        }
    }
    Ok(bytes)
}
