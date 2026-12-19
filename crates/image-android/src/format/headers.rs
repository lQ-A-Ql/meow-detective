use super::{SparseHeader, SPARSE_CHUNK_HEADER_SIZE, SPARSE_HEADER_SIZE, SPARSE_MAGIC};
use crate::error::{Result, SparseImageError};
use std::io::Read;

pub(super) fn parse_header<R: Read>(source: &mut R, source_size: u64) -> Result<SparseHeader> {
    let mut bytes = [0u8; 28];
    source.read_exact(&mut bytes)?;
    let header = SparseHeader {
        major_version: u16::from_le_bytes([bytes[4], bytes[5]]),
        minor_version: u16::from_le_bytes([bytes[6], bytes[7]]),
        file_header_size: u16::from_le_bytes([bytes[8], bytes[9]]),
        chunk_header_size: u16::from_le_bytes([bytes[10], bytes[11]]),
        block_size: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
        total_blocks: u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
        total_chunks: u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
        image_checksum: u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
    };
    let magic = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if magic != SPARSE_MAGIC {
        return Err(SparseImageError::InvalidHeader(format!(
            "unexpected magic 0x{magic:08x}"
        )));
    }
    if header.major_version != 1 {
        return Err(SparseImageError::InvalidHeader(format!(
            "unsupported major version {}",
            header.major_version
        )));
    }
    if header.file_header_size < SPARSE_HEADER_SIZE
        || header.chunk_header_size < SPARSE_CHUNK_HEADER_SIZE
    {
        return Err(SparseImageError::InvalidHeader(
            "header sizes are smaller than the format minimum".to_string(),
        ));
    }
    if header.block_size == 0 || !header.block_size.is_multiple_of(4) {
        return Err(SparseImageError::InvalidHeader(
            "block size must be a non-zero multiple of four".to_string(),
        ));
    }
    if u64::from(header.file_header_size) > source_size {
        return Err(SparseImageError::InvalidHeader(
            "file header extends past the source file".to_string(),
        ));
    }
    Ok(header)
}

pub(super) fn parse_chunk_header<R: Read>(source: &mut R, index: u32) -> Result<(u16, u32, u32)> {
    let mut bytes = [0u8; 12];
    source
        .read_exact(&mut bytes)
        .map_err(|error| SparseImageError::invalid_chunk(index, error.to_string()))?;
    Ok((
        u16::from_le_bytes([bytes[0], bytes[1]]),
        u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
    ))
}
